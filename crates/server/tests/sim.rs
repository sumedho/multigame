//! Gameplay tests against the real server logic, run in-process with no network (see `sim.rs`).
//! Each test simulates several seconds of game time in a fraction of a second.

use bevy::prelude::*;
use game_server::events::GameEvent;
use game_server::combat::SPAWN_SHIELD_TICKS;
use game_server::sim::Sim;
use shared::classes::{Class, Gadget, JET_FUEL};
use shared::conquest::{CAPTURE_SECS, Team, points};
use shared::protocol::*;
use shared::vehicle::{BUGGY_HALF, BUGGY_MAX_HEALTH, Seat, Vehicle};
use shared::weapon::{BODY_DAMAGE, MAX_HEALTH, RESPAWN_TICKS, ShotKind};

/// A spot in the open, away from blocks and vehicles: the map's flat test range.
#[allow(non_snake_case)]
fn OPEN_() -> Vec3 {
    shared::map::test_range()
}

fn kills(sim: &Sim, cause: KillCause) -> usize {
    sim.events_where(|e| matches!(e, GameEvent::PlayerKilled { cause: c, .. } if *c == cause)).len()
}

/// Hold the trigger with `shooter` aimed at `target`, re-aiming every tick, for `ticks`.
fn shoot_at(sim: &mut Sim, shooter: Entity, target: impl Fn(&Sim) -> Vec3, ticks: u32) {
    for _ in 0..ticks {
        let at = target(sim);
        let look = sim.aim_at(shooter, at);
        sim.set_input(shooter, PlayerInput { fire: true, look, ..default() });
        sim.step(1);
    }
    let look = sim.get::<Look>(shooter);
    sim.set_input(shooter, PlayerInput { look, ..default() });
}

#[test]
fn each_step_is_one_tick() {
    let mut sim = Sim::new();
    let t0 = sim.tick();
    sim.step(10);
    assert_eq!(sim.tick() - t0, 10);
}

#[test]
fn bots_spawn_and_wander() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 3, ..default() });
    let bots = sim.events_where(|e| matches!(e, GameEvent::BotSpawned { .. }));
    assert_eq!(bots.len(), 3);
    let mut q = sim.world().query_filtered::<(Entity, &Position), With<game_server::bots::Bot>>();
    let start: Vec<(Entity, Vec3)> = q.iter(sim.app.world()).map(|(e, p)| (e, p.0)).collect();
    sim.step_secs(2.0);
    for (e, p) in start {
        assert!(sim.pos(e).distance(p) > 3.0, "bot {e:?} should have moved");
    }
}

#[test]
fn buggies_settle_into_a_level_hover() {
    let mut sim = Sim::new();
    sim.step_secs(2.0);
    let vehicles = sim.vehicles();
    assert_eq!(vehicles.len(), shared::vehicle::vehicle_spawns().len());
    for v in vehicles {
        let kind = sim.get::<Vehicle>(v);
        let (pos, rot, vel) = sim.vehicle_pose(v);
        let clearance = pos.y - kind.half().y - shared::terrain::height_at(pos);
        // The gunship sits on the ground; everything else hovers (the Wasp on its cushion).
        let expected = match kind {
            Vehicle::Gunship => -0.05..0.1,
            Vehicle::Bike => 0.5..1.2,
            _ => 0.4..0.9,
        };
        assert!(expected.contains(&clearance), "{kind:?} sits {clearance} above the ground");
        assert!((rot * Vec3::Y).y > 0.99, "{kind:?} should be level");
        assert!(vel.length() < 0.1, "{kind:?} should be still: {vel}");
    }
}

#[test]
fn players_walk_forward() {
    let mut sim = Sim::new();
    let p = sim.spawn_player(OPEN_());
    // Yaw 0 faces -Z.
    sim.hold(p, PlayerInput { forward: 1, look: Look::default(), ..default() }, 64);
    let moved = OPEN_() - sim.pos(p);
    assert!(moved.z > 5.0 && moved.x.abs() < 0.01, "moved {moved}");
}

#[test]
fn six_body_shots_kill_and_the_victim_respawns() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -15.0));
    // About 1.1s of fire: 12 shots, plenty.
    shoot_at(&mut sim, shooter, |s| s.pos(target) + Vec3::Y * 0.8, 70);
    let hits = sim.events_where(|e| matches!(e, GameEvent::PlayerHit { cause: KillCause::Plasma, .. }));
    assert_eq!(hits.len() as u16, MAX_HEALTH.div_ceil(BODY_DAMAGE), "{hits:?}");
    assert_eq!(kills(&sim, KillCause::Plasma), 1);
    assert!(!sim.health(target).is_alive());
    assert_eq!(sim.get::<Score>(shooter).kills, 1);

    sim.step(RESPAWN_TICKS as u32 + 2);
    assert!(sim.health(target).is_alive());
    assert_eq!(sim.health(target).hp, MAX_HEALTH);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::PlayerRespawned { .. })).len(), 1);
}

#[test]
fn headshots_kill_in_four() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    shoot_at(&mut sim, shooter, |s| s.pos(target) + Vec3::Y * 1.6, 40);
    assert_eq!(
        sim.events_where(|e| matches!(e, GameEvent::PlayerHit { .. })).len() as u16,
        MAX_HEALTH.div_ceil(shared::weapon::HEAD_DAMAGE)
    );
    assert_eq!(kills(&sim, KillCause::Headshot), 1);
}

#[test]
fn walls_stop_shots() {
    let mut sim = Sim::new();
    // The tower at point C is between them.
    let c = points()[2].pos;
    let shooter = sim.spawn_player_on(Team::Cobalt, c + Vec3::new(0.0, 0.0, -10.0));
    sim.spawn_player_on(Team::Ember, c + Vec3::new(4.0, 0.0, 20.0));
    shoot_at(&mut sim, shooter, move |_| c + Vec3::new(0.0, 1.0, 20.0), 60);
    assert!(sim.events_where(|e| matches!(e, GameEvent::PlayerHit { .. })).is_empty());
}

/// A spot `dist` from `target` that's clear of the level, with a clear line of fire to it.
fn firing_spot(target: Vec3, dist: f32) -> Vec3 {
    (0..36)
        .map(|i| {
            let a = i as f32 / 36.0 * std::f32::consts::TAU;
            let p = target + Vec3::new(a.cos(), 0.0, a.sin()) * dist;
            p.with_y(shared::terrain::height_at(p))
        })
        .find(|p| {
            let eye = *p + Vec3::Y * shared::movement::EYE_HEIGHT;
            !shared::movement::collides_with_level(*p, &shared::level::NO_RUBBLE) && shared::weapon::level_hit(eye, target, &shared::level::NO_RUBBLE).is_none()
        })
        .expect("no clear firing spot")
}

/// A player standing next to the buggy at Cobalt's base, and the buggy.
fn player_by_buggy(sim: &mut Sim) -> (Entity, Entity) {
    sim.step_secs(1.0); // Let the buggies settle.
    let v = sim.vehicle_near(Vehicle::Buggy, points()[0].pos);
    let (vpos, ..) = sim.vehicle_pose(v);
    let at = vpos + Vec3::new(-2.0, 0.0, 0.0);
    let p = sim.spawn_player_on(Team::Cobalt, at.with_y(shared::terrain::height(at.x, at.z)));
    (p, v)
}

#[test]
fn get_in_drive_and_get_out() {
    let mut sim = Sim::new();
    let (p, v) = player_by_buggy(&mut sim);
    let start = sim.vehicle_pose(v).0;

    sim.interact(p);
    let seat = sim.seat(p).expect("should be in the buggy");
    assert_eq!((seat.vehicle, seat.seat), (v, Seat::Driver));

    // Two seconds of throttle.
    sim.hold(p, PlayerInput { forward: 1, look: Look::default(), ..default() }, 128);
    let (pos, rot, _) = sim.vehicle_pose(v);
    assert!(pos.distance(start) > 10.0, "should have driven off: {start} -> {pos}");
    assert!((rot * Vec3::Y).y > 0.9, "should still be upright");
    // The driver rides along at the seat.
    assert!(sim.pos(p).distance(pos) < 2.0);

    sim.step_secs(2.0); // Coast to a stop.
    sim.interact(p);
    assert!(sim.seat(p).is_none(), "should be out");
    assert!(sim.pos(p).distance(sim.vehicle_pose(v).0) < 4.0, "should be next to it");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::EnteredVehicle { .. })).len(), 1);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::ExitedVehicle { .. })).len(), 1);
}

#[test]
fn second_player_in_becomes_gunner() {
    let mut sim = Sim::new();
    let (driver, v) = player_by_buggy(&mut sim);
    let gunner = sim.spawn_player_on(Team::Cobalt, sim.pos(driver) + Vec3::Z * 0.5);
    sim.interact(driver);
    sim.interact(gunner);
    assert_eq!(sim.seat(gunner).map(|s| (s.vehicle, s.seat)), Some((v, Seat::Weapons)));
    // A third doesn't fit.
    let third = sim.spawn_player_on(Team::Cobalt, sim.pos(driver) - Vec3::Z * 0.5);
    sim.interact(third);
    assert!(sim.seat(third).is_none());
}

fn shots_of(sim: &mut Sim, kind: ShotKind) -> usize {
    let world = sim.world();
    world.query::<&game_server::combat::Projectile>().iter(world).filter(|p| p.kind == kind).count()
}

#[test]
fn the_buggys_gunner_fires_its_deck_gun_until_it_overheats() {
    let mut sim = Sim::new();
    let (driver, v) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_(), 0.0);
    // The driver has no gun.
    sim.hold(driver, PlayerInput { fire: true, ..default() }, 20);
    assert_eq!(shots_of(&mut sim, ShotKind::Mounted), 0);
    let gunner = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::X * 2.5);
    sim.interact(gunner);
    sim.step(2);
    assert_eq!(sim.seat(gunner).map(|s| s.seat), Some(Seat::Weapons));
    // Up and away, so the rounds are still in the air to count.
    let up = Look { yaw: 0.0, pitch: 0.6 };
    sim.hold(gunner, PlayerInput { fire: true, look: up, ..default() }, 60);
    let fired = shots_of(&mut sim, ShotKind::Mounted);
    assert!((9..=11).contains(&fired), "about ten rounds a second: {fired}");
    // Their own weapon stays put.
    let own = sim.get::<Weapon>(gunner).kind.spec().shot;
    assert_eq!(shots_of(&mut sim, own), 0);
    sim.hold(gunner, PlayerInput { fire: true, look: up, ..default() }, 64 * 5);
    assert!(sim.get::<shared::vehicle::MountedGun>(v).overheated, "five seconds of holding it down overheats it");
}

#[test]
fn c_changes_seats_when_the_other_is_free() {
    let mut sim = Sim::new();
    let (driver, v) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_(), 0.0);
    let press = |sim: &mut Sim, p: Entity| {
        sim.hold(p, PlayerInput { switch_seat: true, ..default() }, 2);
        sim.hold(p, PlayerInput::default(), 2);
    };
    press(&mut sim, driver);
    assert_eq!(sim.seat(driver).map(|s| (s.vehicle, s.seat)), Some((v, Seat::Weapons)));
    // Not straight back again...
    press(&mut sim, driver);
    assert_eq!(sim.seat(driver).map(|s| s.seat), Some(Seat::Weapons));
    // ...but after a moment.
    sim.step(shared::vehicle::SEAT_SWITCH_TICKS as u32);
    press(&mut sim, driver);
    assert_eq!(sim.seat(driver).map(|s| s.seat), Some(Seat::Driver));
    // And not into a seat someone's in.
    let mate = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::X * 2.5);
    sim.interact(mate);
    sim.step(shared::vehicle::SEAT_SWITCH_TICKS as u32);
    press(&mut sim, driver);
    assert_eq!(sim.seat(driver).map(|s| s.seat), Some(Seat::Driver));
    assert_eq!(sim.seat(mate).map(|s| s.seat), Some(Seat::Weapons));
}

#[test]
fn a_tanks_rear_is_its_weak_spot() {
    // The same rocket into the front, and into the back.
    let hit = |from_behind: bool| {
        let mut sim = Sim::new();
        // The tank faces -Z; the engineer is in front of it, or behind.
        let (_, tank) = crewed(&mut sim, Vehicle::Tank, Team::Ember, OPEN_(), 0.0);
        let eng = engineer_with_launcher(&mut sim, OPEN_() + Vec3::Z * if from_behind { 25.0 } else { -25.0 });
        let full = sim.hull(tank);
        for _ in 0..120 {
            let look = sim.aim_at(eng, sim.vehicle_pose(tank).0);
            sim.set_input(eng, PlayerInput { slot: 2, fire: true, look, ..default() });
            sim.step(1);
            if sim.hull(tank) < full {
                break;
            }
        }
        full - sim.hull(tank)
    };
    let rocket = ShotKind::Rocket.spec().vehicle_damage;
    assert_eq!(hit(false), rocket);
    assert_eq!(hit(true), (rocket as f32 * Vehicle::Tank.spec().rear_armor).round() as u16);
}

#[test]
fn a_tanks_turret_takes_a_moment_to_come_round() {
    let mut sim = Sim::new();
    let (driver, tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    // Looking ahead, then suddenly off to the left, firing at once: the shell leaves along where
    // the gun still points (hardly turned), not along the view.
    sim.hold(driver, PlayerInput { look: Look { yaw: 0.0, pitch: 0.1 }, ..default() }, 64);
    let left = Look { yaw: 1.5, pitch: 0.1 };
    sim.hold(driver, PlayerInput { fire: true, look: left, ..default() }, 2);
    let world = sim.world();
    let vel = world.query::<&game_server::combat::Projectile>().iter(world).find(|p| p.kind == ShotKind::Shell).map(|p| p.vel).expect("a shell");
    let yaw = (-vel.x).atan2(-vel.z);
    assert!(yaw > 0.0 && yaw < 0.2, "the gun has barely started round: {yaw}");
    // A second later it's there.
    sim.hold(driver, PlayerInput { look: left, ..default() }, 70);
    let aim = sim.get::<shared::vehicle::VehicleWeapon>(tank).aim_yaw;
    assert!((aim - 1.5).abs() < 1e-3, "{aim}");
}

#[test]
fn buggy_is_destroyed_by_rifle_fire_killing_the_driver_then_respawns() {
    let mut sim = Sim::new();
    let (driver, v) = player_by_buggy(&mut sim);
    sim.interact(driver);
    let shooter = sim.spawn_player_on(Team::Ember, firing_spot(sim.vehicle_pose(v).0, 14.0));
    let spawned_before = sim.events_where(|e| matches!(e, GameEvent::VehicleSpawned { .. })).len();

    // Aim low at the hull so shots hit the buggy, not the driver's head. Stop once it's gone
    // (it takes more than a magazine, so this includes a reload).
    for _ in 0..64 * 8 {
        if !sim.exists(v) {
            break;
        }
        shoot_at(&mut sim, shooter, |s| s.vehicle_pose(v).0 - Vec3::Y * 0.2, 1);
    }
    let hits = sim.events_where(|e| matches!(e, GameEvent::VehicleHit { .. }));
    assert_eq!(hits.len() as u16, BUGGY_MAX_HEALTH.div_ceil(BODY_DAMAGE));
    assert!(!sim.exists(v), "buggy should be gone");
    assert_eq!(kills(&sim, KillCause::Explosion), 1);
    assert!(!sim.health(driver).is_alive());
    assert!(sim.seat(driver).is_none());

    sim.step_secs(shared::vehicle::VEHICLE_RESPAWN_SECS + 0.5);
    let spawned_after = sim.events_where(|e| matches!(e, GameEvent::VehicleSpawned { .. })).len();
    assert_eq!(spawned_after, spawned_before + 1, "buggy should respawn");
    assert_eq!(sim.vehicles().len(), shared::vehicle::vehicle_spawns().len());
}

#[test]
fn driving_into_someone_is_a_roadkill() {
    let mut sim = Sim::new();
    let (driver, v) = player_by_buggy(&mut sim);
    sim.interact(driver);
    // Line up in the open, facing -Z, with someone standing 20m ahead.
    sim.place_vehicle(v, OPEN_() + Vec3::new(0.0, 1.2, 10.0), 0.0);
    sim.step(2);
    let victim = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -10.0));
    sim.hold(driver, PlayerInput { forward: 1, sprint: true, look: Look::default(), ..default() }, 128);
    assert_eq!(kills(&sim, KillCause::Roadkill), 1);
    assert!(!sim.health(victim).is_alive());
}

#[test]
fn bailing_out_at_speed_is_safe() {
    let mut sim = Sim::new();
    let (driver, _) = player_by_buggy(&mut sim);
    sim.interact(driver);
    sim.hold(driver, PlayerInput { forward: 1, sprint: true, look: Look::default(), ..default() }, 96);
    let look = sim.get::<Look>(driver);
    sim.hold(driver, PlayerInput { forward: 1, interact: true, look, ..default() }, 2);
    assert!(sim.seat(driver).is_none());
    sim.step_secs(2.0);
    assert!(sim.health(driver).is_alive(), "shouldn't be run over by the buggy we left");
}

#[test]
fn events_are_numbered_in_order() {
    let mut sim = Sim::new();
    let (p, _) = player_by_buggy(&mut sim);
    sim.interact(p);
    sim.interact(p);
    let seqs: Vec<u64> = sim.events().iter().map(|r| r.seq).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
}

// ---------------------------------------------------------------------------------------------
// Conquest
// ---------------------------------------------------------------------------------------------

#[test]
fn players_are_balanced_across_teams() {
    let mut sim = Sim::new();
    let teams: Vec<Team> = (0..4).map(|i| {
        let p = sim.spawn_player(OPEN_() + Vec3::X * i as f32);
        sim.team(p)
    }).collect();
    assert_eq!(teams, vec![Team::Cobalt, Team::Ember, Team::Cobalt, Team::Ember]);
}

#[test]
fn no_friendly_fire() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let friend = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -10.0));
    let enemy = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -20.0));
    // The friend stands in the line of fire; shots pass through them and hit the enemy behind.
    shoot_at(&mut sim, shooter, |s| s.pos(enemy) + Vec3::Y * 0.8, 20);
    assert_eq!(sim.health(friend).hp, shared::weapon::MAX_HEALTH);
    assert!(sim.health(enemy).hp < shared::weapon::MAX_HEALTH);
}

#[test]
fn standing_on_a_point_captures_it() {
    let mut sim = Sim::new();
    let c = points()[2];
    assert_eq!(sim.point('C').owner, None);
    sim.spawn_player_on(Team::Ember, c.pos + Vec3::new(6.0, 0.0, -2.0));
    sim.step_secs(CAPTURE_SECS + 0.5);
    assert_eq!(sim.point('C').owner, Some(Team::Ember));
    assert_eq!(
        sim.events_where(|e| matches!(e, GameEvent::PointCaptured { point: 'C', team: Team::Ember })).len(),
        1
    );
}

// ---------------------------------------------------------------------------------------------
// Score
// ---------------------------------------------------------------------------------------------

fn scored(sim: &Sim, who: Entity) -> Vec<ScoreReason> {
    let peer = game_server::events::peer_name(sim.get::<PlayerId>(who).0);
    sim.events_where(|e| matches!(e, GameEvent::Scored { peer: p, .. } if *p == peer))
        .into_iter()
        .filter_map(|e| if let GameEvent::Scored { reason, .. } = e { Some(reason) } else { None })
        .collect()
}

#[test]
fn taking_a_point_scores_for_everyone_on_it() {
    let mut sim = Sim::new();
    let c = points()[2];
    let on = sim.spawn_player_on(Team::Ember, c.pos + Vec3::new(6.0, 0.0, -2.0));
    let off = sim.spawn_player_on(Team::Ember, OPEN_());
    sim.step_secs(CAPTURE_SECS + 0.5);
    assert_eq!(scored(&sim, on), [ScoreReason::Capture]);
    assert_eq!(sim.get::<Score>(on).points, ScoreReason::Capture.points());
    assert_eq!(sim.get::<Score>(on).objective, ScoreReason::Capture.points());
    assert_eq!(sim.get::<Score>(off).points, 0, "not for those elsewhere");
}

#[test]
fn kills_and_assists_score() {
    let mut sim = Sim::new();
    let victim = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -15.0));
    let helper = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(-4.0, 0.0, 0.0));
    let killer = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(4.0, 0.0, 0.0));
    sim.step(SPAWN_SHIELD_TICKS as u32 + 2);
    let chest = |sim: &Sim| sim.pos(victim) + Vec3::Y * 1.0;
    // The helper does about half the work, then the killer finishes it.
    while sim.health(victim).hp > 50 {
        shoot_at(&mut sim, helper, chest, 1);
    }
    sim.set_input(helper, PlayerInput::default());
    sim.step(20);
    while sim.health(victim).is_alive() {
        shoot_at(&mut sim, killer, chest, 1);
    }
    sim.step(2);
    assert_eq!(scored(&sim, killer), [ScoreReason::Kill]);
    assert_eq!(scored(&sim, helper), [ScoreReason::Assist]);
    let s = sim.get::<Score>(killer);
    assert_eq!((s.kills, s.points), (1, ScoreReason::Kill.points()));
    let s = sim.get::<Score>(helper);
    assert_eq!((s.kills, s.assists, s.objective, s.support), (0, 1, 0, 0));
}

#[test]
fn a_kill_on_your_own_point_is_also_defence() {
    let mut sim = Sim::new();
    let c = points()[2];
    sim.set_point('C', Some(Team::Cobalt));
    // Two clear spots on the point, 4 m apart, with a clear line between them (there's a house
    // and sandbags at C).
    let chest = Vec3::Y * 1.0;
    let clear = |p: Vec3| shared::conquest::in_zone(&c, p) && !shared::movement::collides_with_level(p, &shared::level::NO_RUBBLE);
    let ground = |x: f32, z: f32| Vec3::new(x, shared::terrain::height(x, z), z);
    let (from, spot) = (-8..=8)
        .flat_map(|i| (-8..=8).map(move |k| (i as f32 * 1.5, k as f32 * 1.5)))
        .map(|(dx, dz)| (ground(c.pos.x + dx, c.pos.z + dz), ground(c.pos.x + dx + 4.0, c.pos.z + dz)))
        .find(|(a, b)| {
            clear(*a) && clear(*b) && shared::weapon::level_hit(*a + chest, *b + chest, &shared::level::NO_RUBBLE).is_none()
        })
        .expect("two clear spots on the point");
    let defender = sim.spawn_player_on(Team::Cobalt, from);
    let attacker = sim.spawn_player_on(Team::Ember, spot);
    sim.step(SPAWN_SHIELD_TICKS as u32 + 2);
    for _ in 0..200 {
        if !sim.health(attacker).is_alive() {
            break;
        }
        shoot_at(&mut sim, defender, |sim| sim.pos(attacker) + Vec3::Y * 1.0, 1);
    }
    sim.step(2);
    assert!(!sim.health(attacker).is_alive(), "attacker at {} hp {}, defender at {}", sim.pos(attacker), sim.health(attacker).hp, sim.pos(defender));
    assert_eq!(scored(&sim, defender), [ScoreReason::Kill, ScoreReason::Defence]);
}

#[test]
fn equal_numbers_contest_a_point() {
    let mut sim = Sim::new();
    let b = points()[1];
    sim.spawn_player_on(Team::Cobalt, b.pos + Vec3::new(6.0, 0.0, 0.0));
    sim.spawn_player_on(Team::Ember, b.pos + Vec3::new(-6.0, 0.0, 0.0));
    sim.step_secs(CAPTURE_SECS * 2.0);
    let st = sim.point('B');
    assert!(st.contested && st.owner.is_none() && st.capture == 0.0, "{st:?}");
}

#[test]
fn deaths_cost_tickets() {
    let mut sim = Sim::new();
    let start = sim.match_state().tickets;
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    shoot_at(&mut sim, shooter, |s| s.pos(target) + Vec3::Y * 1.6, 40);
    let after = sim.match_state().tickets;
    assert_eq!(after[Team::Ember.index()], start[1] - 1);
    assert_eq!(after[Team::Cobalt.index()], start[0]);
}

#[test]
fn holding_most_points_bleeds_the_enemy_and_holding_all_bleeds_them_fast() {
    use shared::conquest::{BLEED_ALL_SECS, BLEED_MAJORITY_SECS};
    let mut sim = Sim::new();
    let start = sim.match_state().tickets;
    // Ember holds two of the three: Cobalt bleeds slowly.
    sim.set_point('B', Some(Team::Ember));
    sim.set_point('C', Some(Team::Ember));
    sim.set_point('D', Some(Team::Cobalt));
    sim.step_secs(BLEED_MAJORITY_SECS * 3.0 + 0.1);
    let mid = sim.match_state().tickets;
    assert_eq!(mid[0], start[0] - 3, "one every {BLEED_MAJORITY_SECS} s");
    assert_eq!(mid[1], start[1]);
    // All three: fast.
    sim.set_point('D', Some(Team::Ember));
    sim.step_secs(BLEED_ALL_SECS * 10.0 + 0.1);
    assert_eq!(sim.match_state().tickets[0], mid[0] - 10, "one every {BLEED_ALL_SECS} s");
}

#[test]
fn you_respawn_at_the_point_you_choose_if_your_team_holds_it() {
    let mut sim = Sim::new();
    sim.set_point('D', Some(Team::Ember));
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    // Ask for D (index 4), then die.
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 40);
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    let d = points()[3];
    assert!((sim.pos(p) - d.pos).with_y(0.0).length() < d.radius, "should spawn at D: {}", sim.pos(p));

    // C isn't Ember's, so asking for it gets you the nearest point Ember does hold: D.
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    sim.teleport(p, OPEN_());
    sim.set_input(p, PlayerInput { spawn_at: 3, ..default() });
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    sim.set_input(p, PlayerInput { spawn_at: 3, ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    assert!((sim.pos(p) - d.pos).with_y(0.0).length() < d.radius, "should spawn at D: {}", sim.pos(p));

    // No choice: your base, in a ring around its flag.
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    sim.teleport(p, OPEN_());
    sim.set_input(p, PlayerInput::default());
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    sim.step(RESPAWN_TICKS as u32 + 2);
    let e = points()[4];
    let from_flag = (sim.pos(p) - e.pos).with_y(0.0).length();
    assert!(from_flag > e.radius && from_flag < e.radius + 10.0, "should spawn around base E: {}", sim.pos(p));
}

#[test]
fn a_round_ends_at_zero_tickets_and_a_new_one_starts() {
    let mut sim = Sim::with(game_server::GamePlugin {
        conquest: game_server::conquest::ConquestSettings { tickets: 1 },
        ..default()
    });
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    sim.set_point('C', Some(Team::Cobalt));
    shoot_at(&mut sim, shooter, |s| s.pos(target) + Vec3::Y * 1.6, 40);
    let m = sim.match_state();
    assert_eq!(m.winner, Some(Team::Cobalt));
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::RoundEnded { winner: Team::Cobalt, .. })).len(), 1);

    // Nobody can move or be hurt between rounds.
    let before = sim.pos(shooter);
    sim.hold(shooter, PlayerInput { forward: 1, look: Look::default(), ..default() }, 64);
    assert_eq!(sim.pos(shooter), before);

    sim.step_secs(shared::conquest::ROUND_RESTART_SECS + 0.5);
    let m = sim.match_state();
    assert!(m.live());
    assert_eq!(m.tickets, [1, 1]);
    assert_eq!(sim.point('C').owner, None, "points reset");
    assert_eq!(sim.get::<Score>(shooter).kills, 0, "scores reset");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::RoundStarted)).len(), 1);
    let a = points()[0];
    assert!((sim.pos(shooter) - a.pos).with_y(0.0).length() < a.radius + 10.0, "back at base");
}

#[test]
fn you_cant_board_an_enemy_vehicle() {
    let mut sim = Sim::new();
    let (driver, _) = player_by_buggy(&mut sim);
    sim.interact(driver);
    let enemy = sim.spawn_player_on(Team::Ember, sim.pos(driver) + Vec3::new(-1.5, 0.0, 0.0));
    sim.interact(enemy);
    assert!(sim.seat(enemy).is_none());
}

#[test]
fn bots_capture_points() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 4, ..default() });
    sim.step_secs(60.0);
    let captured = sim.events_where(|e| matches!(e, GameEvent::PointCaptured { .. }));
    assert!(captured.len() >= 2, "bots should have taken points: {captured:?}");
}

/// A bot on a buggy's gun whose driver has got out stays to cover them by a control point, and
/// doesn't wait about anywhere else.
#[test]
fn a_bot_gunner_covers_a_point_after_the_driver_gets_out() {
    let c = points()[2];
    let by_point = c.pos + Vec3::X * (c.radius + 15.0);
    for (at, stays) in [(by_point, true), (OPEN_(), false)] {
        let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 1, ..default() });
        let bot = sim.world().query_filtered::<Entity, With<game_server::bots::Bot>>().single(sim.app.world()).unwrap();
        let buggy = sim.vehicle_near(Vehicle::Buggy, sim.pos(bot));
        sim.place_vehicle(buggy, at.with_y(shared::terrain::height_at(at) + 1.5), 0.0);
        sim.seat_in(bot, buggy, Seat::Weapons);
        sim.step_secs(8.0);
        assert_eq!(sim.seat(bot).is_some(), stays, "at {at}");
        sim.step_secs(10.0);
        assert!(sim.seat(bot).is_none_or(|s| s.seat != Seat::Weapons), "it moves on in the end");
    }
}

// ---------------------------------------------------------------------------------------------
// Classes and gadgets
// ---------------------------------------------------------------------------------------------

#[test]
fn the_chosen_class_applies_on_respawn() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    assert_eq!(sim.get::<Class>(p), Class::Assault);
    sim.set_input(p, PlayerInput { class_choice: Class::Recon.choice(), ..default() });
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 40);
    sim.set_input(p, PlayerInput { class_choice: Class::Recon.choice(), ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    assert_eq!(sim.get::<Class>(p), Class::Recon);
    assert_eq!(sim.get::<Weapon>(p).kind, shared::weapon::WeaponKind::Marksman);
    assert_eq!(sim.get::<Gadget>(p).fuel, JET_FUEL);
}

#[test]
fn marksman_headshots_kill_in_one() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(shooter, Class::Recon);
    sim.step(2); // Vehicles settle into place.
    let target = sim.spawn_player_on(Team::Ember, firing_spot(OPEN_() + Vec3::Y * 1.6, 30.0));
    shoot_at(&mut sim, shooter, |s| s.pos(target) + Vec3::Y * 1.6, 10);
    assert!(!sim.health(target).is_alive());
    assert_eq!(kills(&sim, KillCause::Headshot), 1);
}

#[test]
fn a_grenade_hurts_everyone_nearby_including_the_thrower() {
    let mut sim = Sim::new();
    let thrower = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let enemy = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(1.5, 0.0, 0.0));
    // Throw it at your own feet.
    let look = Look { yaw: 0.0, pitch: -1.5 };
    sim.hold(thrower, PlayerInput { gadget: true, look, ..default() }, 2);
    assert_eq!(sim.get::<Gadget>(thrower).charges, shared::classes::GRENADES - 1);
    sim.step(shared::classes::GRENADE_FUSE_TICKS as u32 + 2);
    let hits = sim.events_where(|e| matches!(e, GameEvent::PlayerHit { cause: KillCause::Grenade, .. }));
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(sim.health(enemy).hp < 50 || !sim.health(enemy).is_alive());
}

#[test]
fn charges_on_the_ground_blow_up_enemy_vehicles_but_ignore_infantry() {
    let mut sim = Sim::new();
    let (driver, v) = player_by_buggy(&mut sim);
    sim.place_vehicle(v, OPEN_() + Vec3::new(0.0, 1.2, 15.0), 0.0);
    let engineer = sim.spawn_player_on(Team::Ember, OPEN_());
    sim.set_class(engineer, Class::Engineer);
    sim.hold(engineer, PlayerInput { gadget: true, ..default() }, 2);
    sim.step(2);
    // Walk off the charge, and have an enemy soldier walk over it: nothing happens.
    sim.teleport(engineer, OPEN_() + Vec3::new(8.0, 0.0, 0.0));
    let walker = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, 2.0));
    sim.hold(walker, PlayerInput { forward: 1, look: Look::default(), ..default() }, 40);
    assert!(sim.health(walker).is_alive());
    assert!(sim.events_where(|e| matches!(e, GameEvent::VehicleHit { .. })).is_empty());

    // Drive the (enemy-crewed) buggy over it.
    sim.seat_in(driver, v, Seat::Driver);
    sim.hold(driver, PlayerInput { forward: 1, look: Look::default(), ..default() }, 96);
    let lost = shared::vehicle::BUGGY_MAX_HEALTH - sim.try_get::<shared::vehicle::VehicleHealth>(v).map_or(0, |h| h.0);
    assert!(lost >= 250, "the charge should have done most of its 300: lost {lost}");
}

#[test]
fn engineers_repair_vehicles() {
    let mut sim = Sim::new();
    let (eng, v) = player_by_buggy(&mut sim);
    sim.set_class(eng, Class::Engineer);
    sim.set_hull(v, 100);
    sim.hold(eng, PlayerInput { gadget: true, ..default() }, 64);
    assert!(sim.hull(v) >= 160, "repaired to {}", sim.hull(v));
    assert_eq!(sim.get::<Gadget>(eng).charges, shared::classes::CHARGES, "repairing doesn't plant charges");
}

#[test]
fn medics_heal_teammates() {
    let mut sim = Sim::new();
    let medic = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(medic, Class::Medic);
    let mate = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(2.0, 0.0, 0.0));
    sim.world().get_mut::<Health>(mate).unwrap().hp = 40;
    sim.hold(medic, PlayerInput { gadget: true, ..default() }, 64);
    let hp = sim.health(mate).hp;
    assert!((65..=75).contains(&hp), "healed to {hp}");
}

#[test]
fn recon_jetpack_flies() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(p, Class::Recon);
    sim.hold(p, PlayerInput { gadget: true, ..default() }, 96);
    assert!(sim.pos(p).y > OPEN_().y + 5.0, "should be flying: {}", sim.pos(p));
}

#[test]
fn recon_jetpack_is_quick_and_fast() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(p, Class::Recon);
    sim.step(4);
    // Lifts off at once: well up within a quarter of a second.
    let start = sim.pos(p);
    sim.hold(p, PlayerInput { gadget: true, ..default() }, 16);
    assert!(sim.pos(p).y > start.y + 0.6, "slow lift-off: {}", sim.pos(p).y - start.y);

    // Carries you sideways faster than sprinting (9.5 m/s), without holding sprint.
    sim.hold(p, PlayerInput::default(), 64);
    sim.world().get_mut::<Gadget>(p).unwrap().fuel = JET_FUEL;
    let start = sim.pos(p);
    sim.hold(p, PlayerInput { gadget: true, forward: 1, ..default() }, 64);
    let moved = (sim.pos(p) - start).with_y(0.0).length();
    assert!(moved > 10.0, "jetted only {moved} m in a second");

    // Catches a fall quickly: falling at 20 m/s, it's climbing again within 0.6 s.
    sim.teleport(p, OPEN_() + Vec3::Y * 40.0);
    sim.world().get_mut::<Velocity>(p).unwrap().0 = Vec3::NEG_Y * 20.0;
    sim.world().get_mut::<Gadget>(p).unwrap().fuel = JET_FUEL;
    sim.hold(p, PlayerInput { gadget: true, ..default() }, 38);
    let vy = sim.get::<Velocity>(p).y;
    assert!(vy > 0.0, "still falling at {vy} m/s");
}

#[test]
fn recon_jetpack_flies_where_you_look() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(p, Class::Recon);
    sim.step(4);
    let fly = |sim: &mut Sim, pitch: f32, at: Vec3| {
        sim.teleport(p, at);
        sim.world().get_mut::<Velocity>(p).unwrap().0 = Vec3::ZERO;
        sim.world().get_mut::<Gadget>(p).unwrap().fuel = JET_FUEL;
        let look = Look { yaw: 0.0, pitch };
        sim.hold(p, PlayerInput { gadget: true, forward: 1, look, ..default() }, 48);
        sim.pos(p) - at
    };
    let high = OPEN_() + Vec3::Y * 30.0;
    // Looking steeply up: mostly up.
    let up = fly(&mut sim, 1.2, OPEN_());
    assert!(up.y > 6.0 && up.y > -up.z * 1.5, "looking up went {up}");
    // Looking level: forward (-Z), holding its height.
    let level = fly(&mut sim, 0.0, high);
    assert!(-level.z > 7.0 && level.y.abs() < 2.5, "looking level went {level}");
    // Looking down: a dive.
    let down = fly(&mut sim, -0.8, high);
    assert!(down.y < -4.0 && -down.z > 4.0, "looking down went {down}");
}

// ---------------------------------------------------------------------------------------------
// Tank and gunship
// ---------------------------------------------------------------------------------------------

/// The look that points a vehicle's gun (from its muzzle, not the driver's eye) at `target`.
fn aim_gun(sim: &mut Sim, vehicle: Entity, target: Vec3) -> Look {
    let kind = sim.get::<Vehicle>(vehicle);
    let (pos, rot, _) = sim.vehicle_pose(vehicle);
    let pivot = pos + rot * kind.spec().gun.unwrap().pivot;
    let d = (target - pivot).normalize();
    Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.asin() }
}

/// A crewed vehicle of `kind`, moved into the open at `at` facing `yaw`, with its driver.
fn crewed(sim: &mut Sim, kind: Vehicle, team: Team, at: Vec3, yaw: f32) -> (Entity, Entity) {
    sim.step_secs(1.0);
    let v = sim.vehicle_near(kind, at);
    sim.place_vehicle(v, at + Vec3::Y * (kind.half().y + 0.5), yaw);
    let driver = sim.spawn_player_on(team, at + Vec3::X * 4.0);
    sim.seat_in(driver, v, Seat::Driver);
    sim.step_secs(1.0);
    (driver, v)
}

#[test]
fn the_tank_is_slower_than_the_buggy() {
    let mut sim = Sim::new();
    let (tank_driver, tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    let (buggy_driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_() + Vec3::X * 12.0, 0.0);
    let t0 = sim.vehicle_pose(tank).0;
    let b0 = sim.vehicle_pose(buggy).0;
    sim.set_input(tank_driver, PlayerInput { forward: 1, ..default() });
    sim.hold(buggy_driver, PlayerInput { forward: 1, ..default() }, 96);
    let tank_moved = sim.vehicle_pose(tank).0.distance(t0);
    let buggy_moved = sim.vehicle_pose(buggy).0.distance(b0);
    assert!(tank_moved > 4.0, "tank should move: {tank_moved}");
    assert!(buggy_moved > tank_moved * 1.5, "buggy {buggy_moved} vs tank {tank_moved}");
}

#[test]
fn the_buggy_is_fast() {
    let mut sim = Sim::new();
    let (driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_(), 0.0);
    sim.hold(driver, PlayerInput { forward: 1, ..default() }, 128);
    let speed = sim.vehicle_pose(buggy).2.with_y(0.0).length();
    assert!(speed > 21.0, "only {speed} m/s after two seconds");
}

#[test]
fn the_buggy_hops_over_a_building_then_floats_down() {
    let mut sim = Sim::new();
    let (driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_(), 0.0);
    let rest = sim.vehicle_pose(buggy).0.y;
    sim.hold(driver, PlayerInput { jump: true, ..default() }, 2);
    sim.set_input(driver, PlayerInput::default());

    // Up fast, high enough for its underside to clear a one-storey building (a hab is 3 m).
    let (mut peak, mut peak_tick) = (rest, 0);
    for t in 0..96 {
        sim.step(1);
        let y = sim.vehicle_pose(buggy).0.y;
        if y > peak {
            (peak, peak_tick) = (y, t);
        }
    }
    let ground = shared::terrain::height_at(OPEN_());
    let clearance = peak - BUGGY_HALF.y - ground;
    assert!(clearance > 3.6, "underside only {clearance} m up");
    assert!(peak_tick < 80, "took {peak_tick} ticks to get up there");

    // Then floats down slowly: never faster than a few m/s, and takes a while.
    let mut ticks = 0;
    while sim.vehicle_pose(buggy).0.y > rest + 0.5 && ticks < 640 {
        sim.step(1);
        ticks += 1;
        let vy = sim.vehicle_pose(buggy).2.y;
        assert!(vy > -3.6, "dropping at {vy} m/s");
    }
    assert!(ticks > 96, "came down in {ticks} ticks");
    assert!(ticks < 640, "never came down");
}

#[test]
fn tank_shells_wreck_a_buggy_in_two_hits() {
    let mut sim = Sim::new();
    let (gunner, _tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    let target = sim.vehicle_near(Vehicle::Buggy, OPEN_());
    sim.place_vehicle(target, OPEN_() + Vec3::new(0.0, 1.2, -25.0), 0.0);
    sim.step(30);
    // Aim at the buggy and hold fire through two reloads.
    for _ in 0..(64 * 5) {
        if !sim.exists(target) {
            break;
        }
        let at = sim.vehicle_pose(target).0;
        let look = aim_gun(&mut sim, _tank, at);
        sim.set_input(gunner, PlayerInput { fire: true, look, ..default() });
        sim.step(1);
    }
    assert!(!sim.exists(target), "buggy should be destroyed");
    let hits = sim.events_where(|e| matches!(e, GameEvent::VehicleHit { damage: 280, .. }));
    assert_eq!(hits.len(), 2);
}

#[test]
fn tank_shell_splash_kills_infantry() {
    let mut sim = Sim::new();
    let (gunner, _) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    let soldier = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -20.0));
    // Aim at their feet: the splash does the work.
    let tank = sim.seat(gunner).unwrap().vehicle;
    let at = sim.pos(soldier) + Vec3::Y * 0.1;
    let look = aim_gun(&mut sim, tank, at);
    sim.hold(gunner, PlayerInput { fire: true, look, ..default() }, 40);
    assert_eq!(kills(&sim, KillCause::Shell), 1);
}

#[test]
fn the_tank_gun_elevates_high() {
    let gun = Vehicle::Tank.spec().gun.unwrap();
    let up = shared::vehicle::gun_aim(&gun, &Look { yaw: 0.0, pitch: 1.2 });
    assert!(up.y.asin() > 0.8, "should reach about 49 degrees: {}", up.y.asin());
}

#[test]
fn the_tank_machine_gun_cuts_down_infantry_and_switches_back() {
    use shared::vehicle::VehicleWeapon;
    let mut sim = Sim::new();
    let (driver, tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    let soldier = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -25.0));
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    let shells = sim.get::<VehicleWeapon>(tank).ammo;
    // Machine gun (2) on their chest for two seconds.
    for _ in 0..128 {
        let chest = sim.pos(soldier) + Vec3::Y * 1.0;
        let look = aim_gun(&mut sim, tank, chest);
        sim.set_input(driver, PlayerInput { fire: true, slot: 2, look, ..default() });
        sim.step(1);
    }
    assert!(sim.get::<VehicleWeapon>(tank).coax_active);
    assert!(!sim.health(soldier).is_alive(), "the machine gun should kill them");
    // Held down, it overheats within about 4 s, and then won't fire until it's cooled.
    sim.hold(driver, PlayerInput { fire: true, slot: 2, ..default() }, 64 * 3);
    assert!(sim.get::<VehicleWeapon>(tank).overheated, "should overheat");
    let shots = sim.world().query::<&game_server::combat::Projectile>().iter(sim.world()).count();
    sim.hold(driver, PlayerInput { fire: true, slot: 2, ..default() }, 32);
    let after = sim.world().query::<&game_server::combat::Projectile>().iter(sim.world()).filter(|p| p.kind == ShotKind::Coax && p.ticks_left > ShotKind::Coax.spec().lifetime_ticks - 32).count();
    assert_eq!(after, 0, "locked while overheated ({shots} in flight before)");
    sim.hold(driver, PlayerInput { slot: 2, ..default() }, 64 * 3);
    assert_eq!(sim.get::<VehicleWeapon>(tank).ammo, shells, "no shells used");
    // Back to the cannon (1): one shell.
    sim.hold(driver, PlayerInput { fire: true, slot: 1, ..default() }, 4);
    let gun = sim.get::<VehicleWeapon>(tank);
    assert!(!gun.coax_active);
    assert_eq!(gun.ammo, shells - 1);
}

#[test]
fn the_tank_driver_is_protected_by_the_hull() {
    let mut sim = Sim::new();
    let (driver, tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    let shooter = sim.spawn_player_on(Team::Ember, firing_spot(sim.vehicle_pose(tank).0, 15.0));
    shoot_at(&mut sim, shooter, |s| s.pos(driver) + Vec3::Y * 1.0, 64);
    assert!(sim.events_where(|e| matches!(e, GameEvent::PlayerHit { .. })).is_empty());
    assert!(!sim.events_where(|e| matches!(e, GameEvent::VehicleHit { .. })).is_empty());
}

#[test]
fn the_gunship_takes_off_hovers_and_flies() {
    let mut sim = Sim::new();
    let (pilot, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
    let ground = sim.vehicle_pose(ship).0;
    sim.hold(pilot, PlayerInput { jump: true, ..default() }, 128);
    let up = sim.vehicle_pose(ship).0;
    assert!(up.y - ground.y > 10.0, "should have climbed: {} -> {}", ground.y, up.y);
    // Hands off: it holds its altitude.
    sim.step(128);
    let hold = sim.vehicle_pose(ship).0;
    assert!((hold.y - up.y).abs() < 4.0, "should hover: {} -> {}", up.y, hold.y);
    // Forward, the way the pilot is looking (-Z).
    sim.hold(pilot, PlayerInput { forward: 1, ..default() }, 128);
    let flown = sim.vehicle_pose(ship).0;
    assert!(hold.z - flown.z > 15.0, "should fly forward: {hold} -> {flown}");
    let (_, rot, _) = sim.vehicle_pose(ship);
    assert!((rot * Vec3::Y).y > 0.8, "should stay roughly level");
}

#[test]
fn an_abandoned_gunship_falls_and_crashes() {
    let mut sim = Sim::new();
    let (pilot, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
    // Climb high, then bail out.
    sim.hold(pilot, PlayerInput { jump: true, ..default() }, 64 * 6);
    let high = sim.vehicle_pose(ship).0.y;
    assert!(high > 40.0, "climbed to {high}");
    sim.interact(pilot);
    assert!(sim.seat(pilot).is_none());
    sim.step_secs(6.0);
    let crashes = sim.events_where(|e| matches!(e, GameEvent::VehicleDestroyed { .. }));
    assert_eq!(crashes.len(), 1, "it should hit the ground hard enough to be destroyed");
}

#[test]
fn the_gunship_autocannon_hits_ground_targets() {
    let mut sim = Sim::new();
    let (pilot, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
    sim.hold(pilot, PlayerInput { jump: true, ..default() }, 64);
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -18.0));
    for _ in 0..64 {
        let (pos, ..) = sim.vehicle_pose(ship);
        let d = (sim.pos(target) + Vec3::Y * 1.0 - pos).normalize();
        let look = Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.asin() };
        sim.set_input(pilot, PlayerInput { fire: true, look, ..default() });
        sim.step(1);
    }
    assert!(!sim.health(target).is_alive(), "should be dead: {:?}", sim.health(target));
}

#[test]
fn ground_vehicles_dont_wreck_themselves_on_walls() {
    let mut sim = Sim::new();
    // Line up 30m east of the tower at C, facing it (-X is yaw +pi/2), and floor it.
    let at = points()[2].pos + Vec3::new(30.0, 0.0, 0.0);
    let (driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, at, std::f32::consts::FRAC_PI_2);
    sim.hold(driver, PlayerInput { forward: 1, sprint: true, look: Look { yaw: std::f32::consts::FRAC_PI_2, pitch: 0.0 }, ..default() }, 64 * 4);
    assert!(sim.exists(buggy) && sim.hull(buggy) == shared::vehicle::BUGGY_MAX_HEALTH);
    assert!(sim.health(driver).is_alive());
}

#[test]
fn players_and_bots_have_names() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 3, ..default() });
    let names: Vec<String> = sim
        .world()
        .query_filtered::<&PlayerName, With<game_server::bots::Bot>>()
        .iter(sim.world())
        .map(|n| n.0.clone())
        .collect();
    assert_eq!(names.len(), 3);
    assert!(names.iter().all(|n| n.ends_with("(bot)")), "{names:?}");
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(unique.len(), 3, "bot names should differ: {names:?}");

    // A player has a placeholder name until their client sends one.
    let p = sim.spawn_player(OPEN_());
    assert!(sim.get::<PlayerName>(p).0.starts_with("Player-"));
}

#[test]
fn you_cant_spawn_at_a_point_under_attack() {
    let mut sim = Sim::new();
    sim.set_point('D', Some(Team::Ember));
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    // An attacker standing on D.
    let d = points()[3];
    let raider = sim.spawn_player_on(Team::Cobalt, d.pos);
    sim.step(2);
    assert!(sim.point('D').attacked);
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    assert!((sim.pos(p) - d.pos).with_y(0.0).length() > d.radius + 20.0, "shouldn't spawn at attacked D: {}", sim.pos(p));
    let _ = raider;
}

#[test]
fn respawning_gives_a_moment_of_protection() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    assert!(!sim.health(p).is_alive());
    sim.step(RESPAWN_TICKS as u32 + 1);
    assert!(sim.health(p).is_alive());
    // Shot at straight after respawning (wherever that is): unharmed while the shield lasts.
    let spawned_at = sim.pos(p);
    sim.teleport(enemy, spawned_at + Vec3::new(0.0, 0.0, -10.0));
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.0, 60);
    assert_eq!(sim.health(p).hp, MAX_HEALTH, "shielded");
    // Firing drops it.
    sim.hold(p, PlayerInput { fire: true, look: sim.get::<Look>(p), ..default() }, 2);
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.0, 30);
    assert!(sim.health(p).hp < MAX_HEALTH, "the shield should drop when you fire");
}

#[test]
fn bots_drive_vehicles_to_the_objective() {
    // Enough bots that some pick vehicles on spawning at their bases.
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 12, ..default() });
    sim.step_secs(25.0);
    let drove = sim.events_where(|e| matches!(e, GameEvent::EnteredVehicle { seat: Seat::Driver, .. })).len();
    assert!(drove >= 1, "no bot got into a vehicle");
    // Some vehicle has left its spawn.
    let moved = sim.vehicles().iter().any(|&v| {
        let pos = sim.vehicle_pose(v).0;
        shared::vehicle::vehicle_spawns().iter().all(|(_, home, _)| (pos - *home).with_y(0.0).length() > 15.0)
    });
    assert!(moved, "bot drivers should head off");
}

#[test]
fn bots_spread_over_several_objectives() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 12, ..default() });
    // The objectives are a good 20 s run from the bases, across a river.
    sim.step_secs(90.0);
    // Without shooting, bots capture: more than just the nearest point each way should have
    // changed hands (flankers go for the second one).
    let captured = sim.events_where(|e| matches!(e, GameEvent::PointCaptured { .. })).len();
    assert!(captured >= 3, "only {captured} captures");
}

/// Mid-river (the west river, between two of its bridges): deep water.
fn river() -> Vec3 {
    let (x, z) = (-118.5, -25.0);
    Vec3::new(x, shared::terrain::height(x, z), z)
}

#[test]
fn staying_in_deep_water_drowns_you() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, river() + Vec3::Y * 3.0);
    let tickets = sim.match_state().tickets;
    sim.step_secs(5.0);
    assert!(sim.health(p).is_alive(), "not yet");
    assert!(sim.get::<Breath>(p).0 < BREATH_TICKS / 4, "breath should be running out");
    sim.step_secs(1.5);
    assert!(!sim.health(p).is_alive(), "should have drowned");
    assert_eq!(kills(&sim, KillCause::Drowned), 1);
    assert_eq!(sim.match_state().tickets[Team::Cobalt.index()], tickets[Team::Cobalt.index()] - 1);
}

#[test]
fn getting_out_in_time_saves_you() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, river() + Vec3::Y * 3.0);
    sim.step_secs(1.0);
    // Swim east to the bank (about 7 m at swimming pace).
    let east = Look { yaw: -std::f32::consts::FRAC_PI_2, pitch: 0.0 };
    sim.hold(p, PlayerInput { forward: 1, look: east, ..default() }, 64 * 4);
    assert!(sim.health(p).is_alive(), "should have made it out");
    sim.step_secs(3.0);
    assert_eq!(sim.get::<Breath>(p).0, BREATH_TICKS, "breath back");
}

#[test]
fn hover_vehicles_skim_over_water() {
    let mut sim = Sim::new();
    let (_, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, river() + Vec3::Y * 2.0, 0.0);
    sim.step_secs(3.0);
    let pos = sim.vehicle_pose(buggy).0;
    let surface = shared::terrain::water_level(pos.x, pos.z).expect("over the river");
    assert!(pos.y > surface, "should hover above the water: {pos} vs surface {surface}");
}

#[test]
fn bots_dont_drown() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 12, ..default() });
    sim.step_secs(120.0);
    assert_eq!(kills(&sim, KillCause::Drowned), 0, "bots should keep out of deep water");
}

// ---------------------------------------------------------------------------------------------
// Blasts, charges and destruction
// ---------------------------------------------------------------------------------------------

fn rubble(sim: &mut Sim) -> shared::level::Rubble {
    let world = sim.world();
    world.query::<&shared::level::Rubble>().single(world).unwrap().clone()
}

/// Set off a blast like a tank shell's (or with the given push and wreck) at `at`, caused by
/// `by`.
fn blast(sim: &mut Sim, by: Entity, at: Vec3, damage: u16, push: f32, wreck: u16) {
    sim.world().resource_mut::<game_server::combat::Explosions>().0.push(game_server::combat::Explosion {
        at,
        radius: 6.0,
        player_damage: damage,
        vehicle_damage: damage,
        attacker: by,
        cause: KillCause::Shell,
        exclude: None,
        push,
        wreck,
        shot: None,
    });
    sim.step(1);
}

/// The house at point C: its west wall is at x = c - 7 (14 x 10).
fn c() -> Vec3 {
    points()[2].pos
}

#[test]
fn blasts_throw_people_up_and_away() {
    let mut sim = Sim::new();
    let bystander = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let other = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, 20.0));
    sim.step(2);
    blast(&mut sim, other, OPEN_() + Vec3::new(-2.0, 0.5, 0.0), 0, 14.0, 0);
    let vel = sim.get::<Velocity>(bystander).0;
    assert!(vel.x > 4.0 && vel.y > 2.0, "should be thrown east and up: {vel}");
    sim.step(40);
    assert!(sim.pos(bystander).x > OPEN_().x + 1.5, "landed at {}", sim.pos(bystander));
}

#[test]
fn blasts_shove_vehicles() {
    let mut sim = Sim::new();
    let (p, v) = player_by_buggy(&mut sim);
    sim.place_vehicle(v, OPEN_() + Vec3::new(0.0, 1.2, 0.0), 0.0);
    sim.step(64);
    let before = sim.vehicle_pose(v).0;
    // Under its west side: it's shoved east, and tips.
    blast(&mut sim, p, before + Vec3::new(-1.6, -0.8, 0.0), 0, 14.0, 0);
    let vel = sim.vehicle_pose(v).2;
    assert!(vel.x > 3.0 && vel.y > 3.0, "should be thrown east and up: {vel}");
    sim.step(20);
    let after = sim.vehicle_pose(v).0;
    assert!(after.x > before.x + 0.5 && after.y > before.y + 0.5, "{before} -> {after}");
}

#[test]
fn a_shell_knocks_a_hole_in_a_wall_and_grenades_chip_at_it() {
    let mut sim = Sim::new();
    let by = sim.spawn_player_on(Team::Ember, OPEN_());
    // On the face of C's house's west wall, below a window.
    let at = c() + Vec3::new(-7.2, 0.6, 3.0);
    blast(&mut sim, by, at, 0, 0.0, shared::classes::GRENADE_WRECK);
    assert_eq!(rubble(&mut sim).count(), 0, "one grenade shouldn't break anything");
    blast(&mut sim, by, at, 0, 0.0, shared::classes::GRENADE_WRECK);
    let two_grenades = rubble(&mut sim).count();
    assert!(two_grenades >= 1, "two grenades in the same spot should");
    let shell = ShotKind::Shell.spec().wreck;
    blast(&mut sim, by, c() + Vec3::new(-7.2, 1.0, -3.0), 0, 0.0, shell);
    let after = rubble(&mut sim);
    assert!(after.count() > two_grenades, "a shell should knock a hole");
    // A hole, not the whole wall: everything that came down was near the blast (or above it).
    for (i, b) in shared::movement::level_blocks().iter().enumerate() {
        if after.is_destroyed(i) {
            let near = |p: Vec3| (b.center - p).with_y(0.0).length() < b.half_size.x.max(b.half_size.z) + 3.0;
            assert!(near(at) || near(c() + Vec3::new(-7.2, 1.0, -3.0)), "{b:?} came down too");
        }
    }
    let wrecked = sim.events_where(|e| matches!(e, GameEvent::StructureDamaged { .. }));
    assert_eq!(wrecked.len(), 2, "{wrecked:?}");
}

#[test]
fn charges_stick_to_walls_and_blow_holes_you_can_walk_through() {
    let mut sim = Sim::new();
    // Walking east at z = c + 3 stops at the house's west wall.
    let walker = sim.spawn_player_on(Team::Cobalt, c() + Vec3::new(-11.0, 0.0, 3.0));
    let east = Look { yaw: -std::f32::consts::FRAC_PI_2, pitch: 0.0 };
    sim.hold(walker, PlayerInput { forward: 1, look: east, ..default() }, 120);
    assert!(sim.pos(walker).x < c().x - 7.0, "the wall should stop you: {}", sim.pos(walker));

    // An engineer sticks a charge low on the wall, backs off and sets it off.
    let eng = sim.spawn_player_on(Team::Ember, c() + Vec3::new(-9.0, 0.0, 3.0));
    sim.set_class(eng, Class::Engineer);
    let look = Look { yaw: east.yaw, pitch: -0.45 };
    sim.hold(eng, PlayerInput { gadget: true, look, ..default() }, 2);
    assert_eq!(sim.get::<Gadget>(eng).charges, shared::classes::CHARGES - 1);
    sim.teleport(eng, c() + Vec3::new(-20.0, 0.0, 3.0));
    sim.teleport(walker, c() + Vec3::new(-20.0, 0.0, 6.0));
    sim.step(30);
    assert_eq!(rubble(&mut sim).count(), 0, "nothing's happened yet");
    sim.hold(eng, PlayerInput { detonate: true, look, ..default() }, 2);
    assert!(rubble(&mut sim).count() >= 2, "should have blown a hole: {}", rubble(&mut sim).count());

    // Now you can walk in through the hole.
    sim.teleport(walker, c() + Vec3::new(-11.0, 0.0, 3.0));
    sim.hold(walker, PlayerInput { forward: 1, look: east, ..default() }, 120);
    assert!(sim.pos(walker).x > c().x - 6.0, "should be inside: {}", sim.pos(walker));
}

#[test]
fn charges_stuck_on_a_vehicle_ride_along_until_set_off() {
    let mut sim = Sim::new();
    let (eng, v) = player_by_buggy(&mut sim);
    sim.set_class(eng, Class::Engineer);
    let look = sim.aim_at(eng, sim.vehicle_pose(v).0);
    sim.hold(eng, PlayerInput { gadget: true, look, ..default() }, 2);
    sim.place_vehicle(v, OPEN_() + Vec3::new(0.0, 1.2, 0.0), 0.0);
    sim.step(30);
    let charge = {
        let world = sim.world();
        world.query::<(&shared::classes::ChargeMarker, &Position)>().iter(world).next().unwrap().1.0
    };
    assert!(charge.distance(sim.vehicle_pose(v).0) < 3.0, "the charge should have come along: {charge}");
    // The engineer's well away (and nowhere near the buggy's new spot) when it goes off.
    sim.hold(eng, PlayerInput { detonate: true, look, ..default() }, 2);
    assert!(sim.hull(v) <= BUGGY_MAX_HEALTH - 250, "hull {}", sim.hull(v));
}

#[test]
fn a_charge_can_drop_a_bridge_into_the_river() {
    let mut sim = Sim::new();
    let by = sim.spawn_player_on(Team::Ember, OPEN_());
    // The centre-lane bridge over the west river: deck along X at (-117, 0), 20 x 8.
    let deck = shared::movement::level_blocks()
        .iter()
        .filter(|b| b.palette == shared::level::PALETTE_FLOOR && (b.center.x + 117.0).abs() < 3.0 && b.center.z.abs() < 3.0)
        .map(|b| b.center.y + b.half_size.y)
        .fold(f32::MIN, f32::max);
    let walker = sim.spawn_player_on(Team::Cobalt, Vec3::new(-117.0, deck + 0.01, 2.5));
    sim.step(30);
    assert!(sim.pos(walker).y > deck - 0.1, "should stand on the deck: {}", sim.pos(walker));
    sim.teleport(walker, Vec3::new(-100.0, 0.0, 30.0));
    blast(&mut sim, by, Vec3::new(-117.0, deck + 0.1, 0.0), 0, 0.0, shared::classes::CHARGE_WRECK);
    // There's a gap right across it now: step onto it anywhere along there and you fall in.
    for z in [-3.0, 0.0, 3.0] {
        sim.teleport(walker, Vec3::new(-117.0, deck + 0.01, z));
        sim.step(64);
        assert!(shared::terrain::is_swimming(sim.pos(walker)), "should be in the river at z = {z}: {}", sim.pos(walker));
    }
}

#[test]
fn a_new_round_puts_everything_back() {
    let mut sim = Sim::new();
    let by = sim.spawn_player_on(Team::Ember, OPEN_());
    blast(&mut sim, by, c() + Vec3::new(-7.2, 1.0, 3.0), 0, 0.0, 250);
    assert!(rubble(&mut sim).count() > 0);
    sim.match_state_mut().lose_tickets(Team::Cobalt, u16::MAX);
    sim.step_secs(shared::conquest::ROUND_RESTART_SECS + 2.0);
    assert_eq!(rubble(&mut sim).count(), 0);
}

// ---------------------------------------------------------------------------------------------
// Ammo and resupplying
// ---------------------------------------------------------------------------------------------

/// The map's first supply of `kind` serving point `name` (or anywhere if `None`).
fn supply(kind: shared::map::SupplyKind, point: Option<char>) -> shared::supply::Supply {
    *shared::supply::supplies()
        .iter()
        .find(|s| s.kind == kind && point.is_none_or(|p| points()[s.point].name == p))
        .expect("no such supply on the map")
}

fn empty_out(sim: &mut Sim, player: Entity) {
    let mut w = sim.world().get_mut::<Weapon>(player).unwrap();
    w.reserve = 0;
    w.ammo = 0;
}

#[test]
fn you_run_dry_after_your_spare_magazines() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.hold(p, PlayerInput { fire: true, ..default() }, 64 * 30);
    let w = sim.get::<Weapon>(p);
    assert!(w.is_dry(), "{w:?}");
    let shots = sim.events_where(|e| matches!(e, GameEvent::PlayerHit { .. })).len();
    assert_eq!(shots, 0);
}

#[test]
fn ammo_crates_refill_the_team_holding_the_point() {
    use shared::map::SupplyKind;
    let crate_at = supply(SupplyKind::Ammo, Some('C'));
    let mut sim = Sim::new();
    sim.set_point('C', Some(Team::Cobalt));
    let mine = sim.spawn_player_on(Team::Cobalt, crate_at.pos);
    let theirs = sim.spawn_player_on(Team::Ember, crate_at.pos + Vec3::X * 0.5);
    for p in [mine, theirs] {
        empty_out(&mut sim, p);
        sim.world().get_mut::<Gadget>(p).unwrap().charges = 0;
    }
    sim.step_secs(3.0);
    let w = sim.get::<Weapon>(mine);
    assert!(w.reserve >= 3 * 30, "refilled to {w:?}");
    assert!(sim.get::<Gadget>(mine).charges >= 1, "and a grenade");
    assert_eq!(sim.get::<Weapon>(theirs).reserve, 0, "not for the enemy");
    assert!(!sim.events_where(|e| matches!(e, GameEvent::Resupplied { .. })).is_empty());

    // Nobody's point, nobody's crate.
    sim.set_point('C', None);
    empty_out(&mut sim, mine);
    sim.step_secs(2.0);
    assert_eq!(sim.get::<Weapon>(mine).reserve, 0);
}

#[test]
fn health_packs_heal_once_then_come_back() {
    use shared::map::SupplyKind;
    use shared::supply::*;
    let pack = *supplies().iter().find(|s| s.kind == SupplyKind::Medkit && s.pos.y < shared::terrain::height(s.pos.x, s.pos.z) + 0.5).unwrap();
    let mut sim = Sim::new();
    let a = sim.spawn_player_on(Team::Cobalt, pack.pos + Vec3::X * 5.0);
    let b = sim.spawn_player_on(Team::Ember, pack.pos + Vec3::X * 5.0);
    for p in [a, b] {
        sim.world().get_mut::<Health>(p).unwrap().hp = 30;
    }
    sim.teleport(a, pack.pos);
    sim.step(2);
    assert_eq!(sim.health(a).hp, 30 + medkit_heal(SupplyKind::Medkit));
    // Gone for now...
    sim.teleport(a, pack.pos + Vec3::X * 5.0);
    sim.teleport(b, pack.pos);
    sim.step(64);
    assert_eq!(sim.health(b).hp, 30);
    // ...and back later.
    sim.step(medkit_respawn_ticks(SupplyKind::Medkit) as u32);
    assert_eq!(sim.health(b).hp, 30 + medkit_heal(SupplyKind::Medkit));
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::PickedUp { .. })).len(), 2);
}

#[test]
fn health_packs_ignore_people_at_full_health_and_upstairs_ones_need_climbing_to() {
    use shared::map::SupplyKind;
    let upstairs = *shared::supply::supplies()
        .iter()
        .find(|s| s.kind == SupplyKind::Medkit && s.pos.y > shared::terrain::height(s.pos.x, s.pos.z) + 3.0)
        .unwrap();
    let mut sim = Sim::new();
    // Standing on the ground floor right under it doesn't count.
    let below = Vec3::new(upstairs.pos.x, shared::terrain::height(upstairs.pos.x, upstairs.pos.z), upstairs.pos.z);
    let p = sim.spawn_player_on(Team::Cobalt, below);
    sim.world().get_mut::<Health>(p).unwrap().hp = 30;
    sim.step(10);
    assert_eq!(sim.health(p).hp, 30);
    // A healthy player walks over it and leaves it there; a hurt one takes it.
    sim.world().get_mut::<Health>(p).unwrap().hp = MAX_HEALTH;
    sim.teleport(p, upstairs.pos);
    sim.step(10);
    assert!(sim.events_where(|e| matches!(e, GameEvent::PickedUp { .. })).is_empty());
    sim.world().get_mut::<Health>(p).unwrap().hp = 30;
    sim.step(2);
    assert_eq!(sim.health(p).hp, 70);
}

#[test]
fn the_dead_drop_an_ammo_pouch_anyone_can_pick_up() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let victim = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -15.0));
    shoot_at(&mut sim, shooter, |s| s.pos(victim) + Vec3::Y * 0.8, 70);
    assert!(!sim.health(victim).is_alive());
    let dropped_at = sim.pos(victim);
    let mut pouches = sim.world().query_filtered::<&Position, With<shared::supply::AmmoPouch>>();
    assert_eq!(pouches.iter(sim.world()).count(), 1);

    // Walking over it with full spares leaves it there...
    sim.teleport(shooter, dropped_at);
    sim.step(2);
    assert_eq!(pouches.iter(sim.world()).count(), 1);
    // ...but someone short takes it.
    sim.world().get_mut::<Weapon>(shooter).unwrap().reserve = 30;
    sim.step(2);
    assert_eq!(sim.get::<Weapon>(shooter).reserve, 90);
    assert_eq!(pouches.iter(sim.world()).count(), 0);
}

#[test]
fn unclaimed_pouches_vanish() {
    let mut sim = Sim::new();
    let shooter = sim.spawn_player_on(Team::Cobalt, OPEN_());
    let victim = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -15.0));
    shoot_at(&mut sim, shooter, |s| s.pos(victim) + Vec3::Y * 0.8, 70);
    sim.step(shared::supply::POUCH_TICKS as u32 + 2);
    let mut pouches = sim.world().query_filtered::<Entity, With<shared::supply::AmmoPouch>>();
    assert_eq!(pouches.iter(sim.world()).count(), 0);
}

#[test]
fn medics_hand_out_ammo() {
    let mut sim = Sim::new();
    let medic = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(medic, Class::Medic);
    let mate = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(2.0, 0.0, 0.0));
    let enemy = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(-2.0, 0.0, 0.0));
    empty_out(&mut sim, mate);
    empty_out(&mut sim, enemy);
    sim.hold(medic, PlayerInput { gadget: true, ..default() }, 64 * 3);
    let r = sim.get::<Weapon>(mate).reserve;
    assert!((60..=120).contains(&r), "handed {r} rounds");
    assert_eq!(sim.get::<Weapon>(enemy).reserve, 0);
}

#[test]
fn tanks_run_out_of_shells_and_rearm_on_a_pad() {
    use shared::map::SupplyKind;
    use shared::vehicle::VehicleWeapon;
    let pad = supply(SupplyKind::Pad, Some('A'));
    let mut sim = Sim::new();
    sim.step_secs(1.0);
    let tank = sim.vehicle_near(Vehicle::Tank, pad.pos);
    // Its spawn is on the base's pad.
    assert!(shared::supply::on_pad(pad.pos, Vehicle::Tank, sim.vehicle_pose(tank).0));
    let driver = sim.spawn_player_on(Team::Cobalt, pad.pos + Vec3::X * 8.0);
    sim.seat_in(driver, tank, Seat::Driver);
    sim.world().get_mut::<VehicleWeapon>(tank).unwrap().ammo = 0;
    sim.set_hull(tank, 1000);
    sim.step_secs(4.0);
    let gun = sim.get::<VehicleWeapon>(tank);
    assert!((5..=7).contains(&gun.ammo), "rearmed to {}", gun.ammo);
    assert!(sim.hull(tank) > 1100, "and repaired to {}", sim.hull(tank));

    // Not for the enemy, even on a pad.
    sim.world().entity_mut(driver).insert(Team::Ember);
    sim.world().get_mut::<VehicleWeapon>(tank).unwrap().ammo = 0;
    sim.step_secs(2.0);
    assert_eq!(sim.get::<VehicleWeapon>(tank).ammo, 0);
}

#[test]
fn engineers_rearm_vehicles_and_an_empty_tank_cant_fire() {
    use shared::vehicle::VehicleWeapon;
    let mut sim = Sim::new();
    let (driver, tank) = crewed(&mut sim, Vehicle::Tank, Team::Cobalt, OPEN_(), 0.0);
    sim.world().get_mut::<VehicleWeapon>(tank).unwrap().ammo = 0;
    sim.hold(driver, PlayerInput { fire: true, ..default() }, 64);
    // Nothing fired (firing starts the reload cooldown).
    assert_eq!(sim.get::<VehicleWeapon>(tank).cooldown, 0);

    let eng = sim.spawn_player_on(Team::Cobalt, sim.vehicle_pose(tank).0 + Vec3::new(3.5, 0.0, 0.0));
    let ground = shared::terrain::height_at(sim.pos(eng));
    sim.teleport(eng, sim.pos(eng).with_y(ground));
    sim.set_class(eng, Class::Engineer);
    sim.hold(eng, PlayerInput { gadget: true, ..default() }, 64 * 3);
    let ammo = sim.get::<VehicleWeapon>(tank).ammo;
    assert!((2..=4).contains(&ammo), "loaded {ammo} shells");
}

#[test]
fn bots_low_on_ammo_go_and_resupply() {
    let mut sim = Sim::new();
    let bot = game_server::bots::spawn_bot(sim.world(), None);
    sim.step(2);
    {
        let mut w = sim.world().get_mut::<Weapon>(bot).unwrap();
        w.reserve = 0;
        w.ammo = 5;
    }
    sim.step_secs(20.0);
    let w = sim.get::<Weapon>(bot);
    assert!(w.reserve >= 60, "the bot should have restocked at its base's crate: {w:?}");
    assert!(!sim.events_where(|e| matches!(e, GameEvent::Resupplied { .. })).is_empty());
}

#[test]
fn bot_tankers_go_back_to_a_pad_for_shells() {
    use shared::vehicle::VehicleWeapon;
    let mut sim = Sim::new();
    sim.step(2);
    let pad = supply(shared::map::SupplyKind::Pad, Some('A'));
    let bot = game_server::bots::spawn_bot(sim.world(), Some(pad.pos + Vec3::new(30.0, 0.0, 0.0)));
    let tank = sim.vehicle_near(Vehicle::Tank, pad.pos);
    // Out in the field, out of shells.
    let out = Vec3::new(-110.0, 0.0, -30.0);
    let out = out.with_y(shared::terrain::height(out.x, out.z));
    sim.place_vehicle(tank, out + Vec3::Y * 1.5, 0.0);
    sim.world().get_mut::<VehicleWeapon>(tank).unwrap().ammo = 0;
    sim.seat_in(bot, tank, Seat::Driver);
    sim.step_secs(40.0);
    let gun = sim.get::<VehicleWeapon>(tank);
    assert!(gun.ammo >= 6, "should have rearmed: {} shells, at {}", gun.ammo, sim.vehicle_pose(tank).0);
}

// ---------------------------------------------------------------------------------------------
// The engineer's guided launcher
// ---------------------------------------------------------------------------------------------

fn engineer_with_launcher(sim: &mut Sim, at: Vec3) -> Entity {
    let eng = sim.spawn_player_on(Team::Cobalt, at);
    sim.set_class(eng, Class::Engineer);
    sim.hold(eng, PlayerInput { slot: 2, ..default() }, shared::weapon::SWITCH_TICKS as u32 + 2);
    assert_eq!(sim.get::<Weapon>(eng).kind, shared::weapon::WeaponKind::Launcher);
    eng
}

fn rockets(sim: &mut Sim) -> Vec<Vec3> {
    let world = sim.world();
    world.query::<&game_server::combat::Projectile>().iter(world).filter(|p| p.kind == ShotKind::Rocket).map(|p| p.pos).collect()
}

#[test]
fn holding_the_trigger_steers_the_rocket_and_letting_go_doesnt() {
    for steer in [true, false] {
        let mut sim = Sim::new();
        let eng = engineer_with_launcher(&mut sim, OPEN_());
        // Fire straight ahead (-Z), then look 45 degrees to the right.
        sim.hold(eng, PlayerInput { slot: 2, fire: true, ..default() }, 3);
        let right = Look { yaw: -0.8, pitch: 0.0 };
        sim.hold(eng, PlayerInput { slot: 2, fire: steer, look: right, ..default() }, 28);
        let r = rockets(&mut sim);
        assert_eq!(r.len(), 1, "one rocket in flight");
        let sideways = r[0].x - OPEN_().x;
        if steer {
            assert!(sideways > 6.0, "a held trigger steers it right: {sideways}");
        } else {
            assert!(sideways.abs() < 0.5, "a released rocket flies straight on: {sideways}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The gunship's gunner and wing missiles
// ---------------------------------------------------------------------------------------------

fn wing_missiles(sim: &mut Sim) -> Vec<Vec3> {
    let world = sim.world();
    world.query::<&game_server::combat::Projectile>().iter(world).filter(|p| p.kind == ShotKind::WingMissile).map(|p| p.pos).collect()
}

/// A Cobalt gunship parked on the range facing -Z, with its pilot and a gunner in the front seat.
fn gunship_with_gunner(sim: &mut Sim) -> (Entity, Entity, Entity) {
    let (pilot, ship) = crewed(sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
    let gunner = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::X * 3.5);
    sim.interact(gunner);
    sim.step(2);
    (pilot, gunner, ship)
}

/// Where the gunner has to look to put their crosshair on `target`.
fn gunner_look(sim: &Sim, ship: Entity, target: Vec3) -> Look {
    let (pos, rot, _) = sim.vehicle_pose(ship);
    let d = (target - shared::vehicle::weapons_eye(pos, rot)).normalize();
    Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.asin() }
}

#[test]
fn the_second_one_into_a_gunship_mans_its_missiles() {
    let mut sim = Sim::new();
    let (_, gunner, ship) = gunship_with_gunner(&mut sim);
    assert_eq!(sim.seat(gunner).map(|s| (s.vehicle, s.seat)), Some((ship, Seat::Weapons)));
    let rack = |sim: &Sim| sim.get::<shared::vehicle::MissileRack>(ship).ammo;
    assert_eq!(rack(&sim), shared::vehicle::MISSILE_RACK);
    let ahead = Look { yaw: 0.0, pitch: 0.0 };
    // One pull of the trigger, one missile, however long it's held (holding steers it).
    sim.hold(gunner, PlayerInput { fire: true, look: ahead, ..default() }, 20);
    assert_eq!(wing_missiles(&mut sim).len(), 1);
    sim.hold(gunner, PlayerInput { fire: true, look: ahead, ..default() }, 100);
    assert_eq!(rack(&sim), shared::vehicle::MISSILE_RACK - 1);
    // And not their own rifle.
    let world = sim.world();
    assert!(world.query::<&game_server::combat::Projectile>().iter(world).all(|p| p.kind == ShotKind::WingMissile));
    // Let go and pull again: the next one.
    sim.hold(gunner, PlayerInput { look: ahead, ..default() }, 2);
    sim.hold(gunner, PlayerInput { fire: true, look: ahead, ..default() }, 2);
    assert_eq!(rack(&sim), shared::vehicle::MISSILE_RACK - 2);
}

#[test]
fn a_pilot_alone_has_no_missiles() {
    let mut sim = Sim::new();
    let (pilot, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
    sim.hold(pilot, PlayerInput { fire: true, ..default() }, 40);
    assert!(wing_missiles(&mut sim).is_empty());
    assert_eq!(sim.get::<shared::vehicle::MissileRack>(ship).ammo, shared::vehicle::MISSILE_RACK);
}

#[test]
fn the_gunner_steers_a_missile_with_the_trigger_held() {
    for steer in [true, false] {
        let mut sim = Sim::new();
        let (_, gunner, _) = gunship_with_gunner(&mut sim);
        // Fire straight ahead (-Z) and a little up, then look 30 degrees to the right.
        sim.hold(gunner, PlayerInput { fire: true, look: Look { yaw: 0.0, pitch: 0.1 }, ..default() }, 3);
        let right = Look { yaw: -0.5, pitch: 0.1 };
        sim.hold(gunner, PlayerInput { fire: steer, look: right, ..default() }, 28);
        let m = wing_missiles(&mut sim);
        assert_eq!(m.len(), 1, "one missile in flight");
        let sideways = m[0].x - OPEN_().x;
        // (It left from a wing rack, 1.55 m to one side.)
        if steer {
            assert!(sideways > 6.0, "a held trigger steers it right: {sideways}");
        } else {
            assert!(sideways.abs() < 2.5, "a released missile flies straight on: {sideways}");
        }
    }
}

#[test]
fn a_steered_missile_hurts_an_enemy_tank() {
    let mut sim = Sim::new();
    let (_, tank) = crewed(&mut sim, Vehicle::Tank, Team::Ember, OPEN_() + Vec3::new(6.0, 0.0, -30.0), 0.0);
    let (_, gunner, ship) = gunship_with_gunner(&mut sim);
    let full = sim.hull(tank);
    for _ in 0..120 {
        let look = gunner_look(&sim, ship, sim.vehicle_pose(tank).0);
        sim.set_input(gunner, PlayerInput { fire: true, look, ..default() });
        sim.step(1);
        if sim.hull(tank) < full {
            break;
        }
    }
    // (Into its rear: the gunship is behind it.)
    let expected = (ShotKind::WingMissile.spec().vehicle_damage as f32 * Vehicle::Tank.spec().rear_armor).round() as u16;
    assert_eq!(full - sim.hull(tank), expected, "one direct hit");
    assert_eq!(sim.get::<shared::vehicle::MissileRack>(ship).ammo, shared::vehicle::MISSILE_RACK - 1);
}

#[test]
fn a_rocket_wrecks_an_enemy_buggy_in_one_hit() {
    let mut sim = Sim::new();
    let (_, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -30.0), 0.0);
    let eng = engineer_with_launcher(&mut sim, OPEN_());
    for _ in 0..120 {
        let look = sim.aim_at(eng, sim.vehicle_pose(buggy).0);
        sim.set_input(eng, PlayerInput { slot: 2, fire: true, look, ..default() });
        sim.step(1);
        if !sim.exists(buggy) {
            break;
        }
    }
    assert!(!sim.exists(buggy), "the buggy should be destroyed");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::VehicleDestroyed { .. })).len(), 1);
    // One rocket, then a reload from the spares.
    let launcher = sim.get::<Weapon>(eng);
    assert_eq!(launcher.reserve + launcher.ammo, 3, "{launcher:?}");
}

#[test]
fn crates_restock_rockets_too() {
    let crate_at = supply(shared::map::SupplyKind::Ammo, Some('A'));
    let mut sim = Sim::new();
    let eng = sim.spawn_player_on(Team::Cobalt, crate_at.pos);
    sim.set_class(eng, Class::Engineer);
    sim.world().get_mut::<Loadout>(eng).unwrap().holstered.as_mut().unwrap().reserve = 0;
    sim.step_secs(2.0);
    let launcher = sim.get::<Loadout>(eng).holstered.unwrap();
    assert!(launcher.reserve >= 2, "{launcher:?}");
}

#[test]
fn rocket_kills_are_credited_as_rockets() {
    let mut sim = Sim::new();
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -20.0));
    let eng = engineer_with_launcher(&mut sim, OPEN_());
    shoot_at_with(&mut sim, eng, |s| s.pos(target) + Vec3::Y * 0.9, 90, 2);
    assert_eq!(kills(&sim, KillCause::Rocket), 1);
}

/// Like `shoot_at`, with a weapon slot held.
fn shoot_at_with(sim: &mut Sim, shooter: Entity, target: impl Fn(&Sim) -> Vec3, ticks: u32, slot: u8) {
    for _ in 0..ticks {
        let at = target(sim);
        let look = sim.aim_at(shooter, at);
        sim.set_input(shooter, PlayerInput { fire: true, look, slot, ..default() });
        sim.step(1);
    }
}

#[test]
fn engineer_bots_take_on_vehicles_with_rockets() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 0, shoot: true, ..default() });
    let bot = game_server::bots::spawn_bot(sim.world(), Some(OPEN_()));
    sim.set_class(bot, Class::Engineer);
    let team = sim.team(bot);
    // An enemy buggy parked 35 m away, in front of it (bots face the middle of the map).
    let ahead = (Vec3::ZERO - OPEN_()).with_y(0.0).normalize() * 35.0;
    let at = OPEN_() + ahead;
    let (_, buggy) = crewed(&mut sim, Vehicle::Buggy, team.other(), at.with_y(shared::terrain::height_at(at)), 0.0);
    sim.teleport(bot, OPEN_());
    for _ in 0..64 * 12 {
        sim.step(1);
        if !sim.exists(buggy) {
            break;
        }
    }
    assert!(!sim.exists(buggy), "the engineer bot should have rocketed the buggy");
    let rocket_hits = sim.events_where(|e| matches!(e, GameEvent::VehicleHit { damage: 420, .. }));
    assert!(!rocket_hits.is_empty(), "with a rocket, not the carbine");
}

// ---------------------------------------------------------------------------------------------
// Pings
// ---------------------------------------------------------------------------------------------

fn ping(sim: &mut Sim, from: Entity, kind: PingKind) {
    sim.world().resource_mut::<game_server::pings::PingQueue>().0.push(game_server::pings::QueuedPing {
        from,
        kind,
        at: OPEN_(),
        target: None,
    });
}

fn pings(sim: &Sim) -> Vec<String> {
    sim.events()
        .into_iter()
        .filter_map(|r| match r.event {
            GameEvent::Pinged { what, .. } => Some(what),
            _ => None,
        })
        .collect()
}

#[test]
fn pings_are_rate_limited_and_the_dead_cant_ping() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.step(1);
    ping(&mut sim, p, PingKind::Attack(1));
    ping(&mut sim, p, PingKind::Here);
    sim.step(1);
    assert_eq!(pings(&sim), vec!["ATTACK B".to_string()], "the second came too soon");
    // Out of range point: ignored.
    sim.step_secs(1.0);
    ping(&mut sim, p, PingKind::Defend(9));
    sim.step(1);
    assert_eq!(pings(&sim).len(), 1);
    sim.world().get_mut::<Health>(p).unwrap().respawn_in = 100;
    sim.step_secs(1.0);
    ping(&mut sim, p, PingKind::Here);
    sim.step(1);
    assert_eq!(pings(&sim).len(), 1, "dead players can't ping");
}

#[test]
fn bots_spot_the_enemies_they_fight() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 0, shoot: true, ..default() });
    let bot = game_server::bots::spawn_bot(sim.world(), Some(OPEN_()));
    let team = sim.team(bot);
    let ahead = (Vec3::ZERO - OPEN_()).with_y(0.0).normalize() * 20.0;
    sim.spawn_player_on(team.other(), OPEN_() + ahead);
    sim.step_secs(3.0);
    assert!(pings(&sim).contains(&"ENEMY".to_string()), "{:?}", pings(&sim));
}

// ---------------------------------------------------------------------------------------------
// The Wasp (flying bike)
// ---------------------------------------------------------------------------------------------

/// A Wasp with a rider, `up` metres over the ground at (x, z), facing `yaw`, moving at `speed`.
fn wasp(sim: &mut Sim, x: f32, z: f32, up: f32, yaw: f32, speed: f32) -> (Entity, Entity) {
    sim.step_secs(0.5);
    let ground = shared::terrain::height(x, z);
    let bike = sim.vehicle_near(Vehicle::Bike, Vec3::new(-150.0, ground, 0.0));
    let at = Vec3::new(x, ground + up, z);
    sim.place_vehicle(bike, at, yaw);
    let forward = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
    // (Its last velocity too, or the sudden speed looks like a crash.)
    sim.world().entity_mut(bike).insert((avian3d::prelude::LinearVelocity(forward * speed), game_server::vehicles::LastVelocity(forward * speed)));
    let rider = sim.spawn_player_on(Team::Cobalt, at + Vec3::X * 3.0);
    sim.seat_in(rider, bike, Seat::Driver);
    (rider, bike)
}

fn height_over_ground(sim: &Sim, bike: Entity) -> f32 {
    let p = sim.vehicle_pose(bike).0;
    p.y - shared::terrain::height(p.x, p.z)
}

#[test]
fn a_parked_wasp_hovers_on_its_cushion() {
    let mut sim = Sim::new();
    sim.step_secs(4.0);
    let bike = sim.vehicle_near(Vehicle::Bike, Vec3::new(-150.0, 0.0, 8.0));
    let h = height_over_ground(&sim, bike);
    assert!((1.1..2.0).contains(&h), "riding {h} m up");
    assert!(sim.vehicle_pose(bike).2.length() < 0.5);
}

#[test]
fn the_wasp_is_fast_and_faster_boosting() {
    // High up and heading south down the west side, clear of everything.
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 40.0, core::f32::consts::PI, 20.0);
    let ahead = Look { yaw: core::f32::consts::PI, pitch: 0.0 };
    sim.hold(rider, PlayerInput { forward: 1, look: ahead, ..default() }, 64 * 4);
    let cruise = sim.vehicle_pose(bike).2.with_y(0.0).length();
    assert!(cruise > 33.0, "cruising at {cruise} m/s");
    sim.hold(rider, PlayerInput { forward: 1, jump: true, look: ahead, ..default() }, 64 * 2);
    let boosted = sim.vehicle_pose(bike).2.with_y(0.0).length();
    assert!(boosted > cruise + 8.0, "boosting at {boosted} m/s");
}

#[test]
fn the_wasp_climbs_with_speed_and_sinks_without_it() {
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 3.0, core::f32::consts::PI, 30.0);
    // Nose up at speed: up it goes.
    let climb = Look { yaw: core::f32::consts::PI, pitch: 0.35 };
    sim.hold(rider, PlayerInput { forward: 1, look: climb, ..default() }, 64 * 3);
    let high = height_over_ground(&sim, bike);
    assert!(high > 15.0, "climbed to {high} m");
    // Level off at speed: it holds its height (roughly).
    let level = Look { yaw: core::f32::consts::PI, pitch: 0.0 };
    sim.hold(rider, PlayerInput { forward: 1, look: level, ..default() }, 64 * 2);
    let held = height_over_ground(&sim, bike);
    assert!(held > high - 4.0, "held {held} m (was {high})");
    // Brake: it slows and sinks, gently.
    let mut fastest_fall: f32 = 0.0;
    for _ in 0..64 * 4 {
        sim.hold(rider, PlayerInput { forward: -1, look: level, ..default() }, 1);
        fastest_fall = fastest_fall.max(-sim.vehicle_pose(bike).2.y);
    }
    let low = height_over_ground(&sim, bike);
    assert!(low < held - 6.0, "should sink when slow: {low} m (was {held})");
    assert!(fastest_fall < 9.0, "sinking, not falling: {fastest_fall} m/s");
}

#[test]
fn the_wasp_slides_through_turns() {
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 30.0, core::f32::consts::PI, 35.0);
    // Swing the view 90 degrees: the nose comes round, leaning into the turn, while it's still
    // sliding the old way.
    let turn = Look { yaw: core::f32::consts::FRAC_PI_2, pitch: 0.0 };
    sim.hold(rider, PlayerInput { forward: 1, look: turn, ..default() }, 40);
    let (_, rot, vel) = sim.vehicle_pose(bike);
    let nose = (rot * Vec3::NEG_Z).with_y(0.0).normalize();
    let slip = nose.angle_between(vel.with_y(0.0).normalize()).to_degrees();
    assert!(slip > 15.0, "slip angle {slip} degrees");
    // Yaw going down is a right turn: it should lean right, into it.
    let up = rot * Vec3::Y;
    let right = (rot * Vec3::X).with_y(0.0).normalize();
    assert!(up.dot(right) > 0.2, "should lean into the turn: up {up}, right {right}");
}

#[test]
fn the_wasp_keeps_its_speed_through_a_turn() {
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 30.0, core::f32::consts::PI, 0.0);
    let ahead = Look { yaw: core::f32::consts::PI, pitch: 0.0 };
    sim.hold(rider, PlayerInput { forward: 1, look: ahead, ..default() }, 64 * 5);
    let before = sim.vehicle_pose(bike).2.length();
    // A hard 90-degree turn at full throttle.
    let turn = Look { yaw: core::f32::consts::FRAC_PI_2, pitch: 0.0 };
    sim.hold(rider, PlayerInput { forward: 1, look: turn, ..default() }, 64 * 2);
    let after = sim.vehicle_pose(bike).2.length();
    assert!(after > before * 0.9, "lost speed in the turn: {before} -> {after} m/s");
}

#[test]
fn the_wasp_seats_two_and_its_passenger_can_shoot() {
    let mut sim = Sim::new();
    sim.step_secs(1.0);
    let bike = sim.vehicle_near(Vehicle::Bike, Vec3::new(-150.0, 0.0, 8.0));
    let at = sim.vehicle_pose(bike).0;
    let a = sim.spawn_player_on(Team::Cobalt, at + Vec3::X * 1.5);
    let b = sim.spawn_player_on(Team::Cobalt, at - Vec3::X * 1.5);
    for p in [a, b] {
        let ground = shared::terrain::height_at(sim.pos(p));
        sim.teleport(p, sim.pos(p).with_y(ground));
    }
    sim.interact(a);
    sim.step(10);
    sim.interact(b);
    sim.step(10);
    assert_eq!(sim.seat(a).map(|s| (s.vehicle, s.seat)), Some((bike, Seat::Driver)));
    assert_eq!(sim.seat(b).map(|s| (s.vehicle, s.seat)), Some((bike, Seat::Gunner)), "a passenger behind the rider");
    // The passenger fires their own weapon; the rider's trigger is the Wasp's gun.
    let shots = |sim: &mut Sim, kind: ShotKind| {
        let world = sim.world();
        world.query::<&game_server::combat::Projectile>().iter(world).filter(|p| p.kind == kind).count()
    };
    sim.hold(b, PlayerInput { fire: true, look: Look { yaw: 1.0, pitch: 0.3 }, ..default() }, 3);
    let own = sim.get::<Weapon>(b).kind.spec().shot;
    assert!(shots(&mut sim, ShotKind::Pulse) == 0 && shots(&mut sim, own) > 0);
    // And no room for a third.
    let c = sim.spawn_player_on(Team::Cobalt, sim.vehicle_pose(bike).0 + Vec3::Z * 2.4);
    let ground = shared::terrain::height_at(sim.pos(c));
    sim.teleport(c, sim.pos(c).with_y(ground));
    sim.interact(c);
    sim.step(10);
    assert!(sim.seat(c).is_none_or(|s| s.vehicle != bike), "no room for a third");
}

#[test]
fn one_rocket_downs_a_wasp_and_its_gun_fires_along_the_nose() {
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 2.0, core::f32::consts::PI, 0.0);
    let ahead = Look { yaw: core::f32::consts::PI, pitch: 0.0 };
    sim.hold(rider, PlayerInput { look: ahead, ..default() }, 64);
    // Look away to the side and fire straight away: the gun fires along the nose (as near the
    // view as its few degrees of play allow), not the view.
    sim.hold(rider, PlayerInput { fire: true, look: Look { yaw: core::f32::consts::PI + 0.5, pitch: 0.0 }, ..default() }, 2);
    let world = sim.world();
    let shots: Vec<Vec3> = world.query::<&game_server::combat::Projectile>().iter(world).filter(|p| p.kind == ShotKind::Pulse).map(|p| p.vel).collect();
    assert!(!shots.is_empty(), "it fired");
    let (_, rot, _) = sim.vehicle_pose(bike);
    let nose = rot * Vec3::NEG_Z;
    let off = shots[0].normalize().angle_between(nose);
    let gun = Vehicle::Bike.spec().gun.unwrap();
    assert!(off < gun.gimbal + gun.spread + 0.01 && off > 0.05, "along the nose, pulled a little towards the view: {off}");
    // Hold the trigger: it overheats (after about 6 s).
    sim.hold(rider, PlayerInput { fire: true, ..default() }, 64 * 5);
    assert!(!sim.get::<shared::vehicle::VehicleWeapon>(bike).overheated, "not after 5 s");
    sim.hold(rider, PlayerInput { fire: true, ..default() }, 64 * 3);
    assert!(sim.get::<shared::vehicle::VehicleWeapon>(bike).overheated);

    let rocket = shared::weapon::ShotKind::Rocket.spec().vehicle_damage;
    let splash = shared::weapon::ShotKind::Rocket.spec().splash_damage;
    assert!(rocket + splash >= Vehicle::Bike.max_health() || rocket >= Vehicle::Bike.max_health(), "a rocket still downs it");
}


// ---------------------------------------------------------------------------------------------
// Abandoned vehicles
// ---------------------------------------------------------------------------------------------

#[test]
fn a_vehicle_left_empty_in_the_field_blows_up_after_a_minute_then_respawns() {
    use game_server::vehicles::ABANDONED_SECS;
    let mut sim = Sim::new();
    sim.step_secs(1.0);
    let buggy = sim.vehicle_near(Vehicle::Buggy, Vec3::new(-145.0, 0.0, 22.0));
    sim.place_vehicle(buggy, OPEN_() + Vec3::Y * 1.5, 0.0);
    // Someone rides it for a while: no countdown.
    let driver = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::X * 4.0);
    sim.seat_in(driver, buggy, Seat::Driver);
    sim.step_secs(ABANDONED_SECS + 5.0);
    assert!(sim.exists(buggy), "occupied vehicles don't self-destruct");
    // They get out and leave it: a minute later it goes.
    sim.world().entity_mut(driver).remove::<shared::vehicle::Seated>();
    sim.step_secs(ABANDONED_SECS - 2.0);
    assert!(sim.exists(buggy), "not yet");
    sim.step_secs(3.0);
    assert!(!sim.exists(buggy), "should have blown itself up");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::VehicleDestroyed { .. })).len(), 1);
    // ...and a fresh one appears back at its spawn.
    sim.step_secs(shared::vehicle::VEHICLE_RESPAWN_SECS + 1.0);
    let fresh = sim.vehicle_near(Vehicle::Buggy, Vec3::new(-145.0, 0.0, 22.0));
    assert!((sim.vehicle_pose(fresh).0 - Vec3::new(-145.0, 0.0, 22.0)).with_y(0.0).length() < 3.0);
}

#[test]
fn a_used_vehicle_left_in_its_base_goes_too() {
    let mut sim = Sim::new();
    sim.step_secs(1.0);
    let home = Vec3::new(-145.0, 0.0, 22.0);
    let buggy = sim.vehicle_near(Vehicle::Buggy, home);
    let driver = sim.spawn_player_on(Team::Cobalt, sim.vehicle_pose(buggy).0 + Vec3::X * 3.0);
    sim.seat_in(driver, buggy, Seat::Driver);
    sim.step(5);
    sim.world().entity_mut(driver).remove::<shared::vehicle::Seated>();
    // Parked right back at its spawn, but it's been used: it still goes.
    sim.step_secs(game_server::vehicles::ABANDONED_SECS + 1.0);
    assert!(!sim.exists(buggy));
}

#[test]
fn vehicles_wait_at_bases_and_at_their_spawns() {
    let mut sim = Sim::new();
    // Base vehicles and the neutral buggies by B and D, untouched for well over a minute.
    sim.step_secs(game_server::vehicles::ABANDONED_SECS + 10.0);
    assert!(sim.events_where(|e| matches!(e, GameEvent::VehicleDestroyed { .. })).is_empty());
    assert_eq!(sim.vehicles().len(), shared::vehicle::vehicle_spawns().len());
}


#[test]
fn the_wasps_rider_takes_half_damage_but_dies_with_it() {
    use game_server::combat::{Damage, DamageQueue, DamageTarget};
    let mut sim = Sim::new();
    let (rider, bike) = wasp(&mut sim, -60.0, -150.0, 2.0, core::f32::consts::PI, 0.0);
    let enemy = sim.spawn_player_on(Team::Ember, OPEN_());
    sim.step(2);
    let hit = |sim: &mut Sim, target, amount| {
        sim.world().resource_mut::<DamageQueue>().0.push(Damage {
            attacker: enemy,
            target,
            amount,
            cause: KillCause::Plasma,
            from: OPEN_(),
            shot: None,
        });
        sim.step(1);
    };
    hit(&mut sim, DamageTarget::Player(rider), 40);
    assert_eq!(sim.health(rider).hp, MAX_HEALTH - 20, "half of 40 gets through");
    // Wreck the bike: the rider goes with it.
    let hull = sim.hull(bike);
    hit(&mut sim, DamageTarget::Vehicle(bike), hull);
    sim.step(2);
    assert!(!sim.health(rider).is_alive());
}

#[test]
fn a_vehicle_hit_twice_as_it_dies_is_destroyed_once() {
    use game_server::combat::{Damage, DamageQueue, DamageTarget};
    let mut sim = Sim::new();
    let (driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, OPEN_(), 0.0);
    let enemy = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -20.0));
    sim.set_hull(buggy, 5);
    // Two hits on the same tick, each enough to finish it.
    for _ in 0..2 {
        sim.world().resource_mut::<DamageQueue>().0.push(Damage {
            attacker: enemy,
            target: DamageTarget::Vehicle(buggy),
            amount: 10,
            cause: KillCause::Plasma,
            from: OPEN_(),
            shot: None,
        });
    }
    sim.step(1);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::VehicleDestroyed { .. })).len(), 1);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::PlayerKilled { .. })).len(), 1);
    assert!(!sim.health(driver).is_alive());
}

#[test]
fn a_gunship_with_a_gunner_aboard_still_takes_crash_damage() {
    let crash = |gunner: bool| {
        let mut sim = Sim::new();
        let (_, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Cobalt, OPEN_(), 0.0);
        if gunner {
            let g = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::X * 6.0);
            sim.seat_in(g, ship, Seat::Weapons);
            sim.step(2);
        }
        let before = sim.hull(ship);
        // A hard landing: 20 m/s lost in one tick.
        sim.world().get_mut::<game_server::vehicles::LastVelocity>(ship).unwrap().0 = Vec3::new(0.0, -20.0, 0.0);
        sim.step(1);
        before - sim.hull(ship)
    };
    let alone = crash(false);
    assert!(alone > 0);
    assert_eq!(crash(true), alone, "a teammate aboard mustn't stop the gunship hurting itself");
}

#[test]
fn e_boards_the_free_wasp_next_to_a_taken_one() {
    let mut sim = Sim::new();
    let bikes: Vec<Entity> = sim.vehicles().into_iter().filter(|v| sim.get::<Vehicle>(*v) == Vehicle::Bike).collect();
    let (taken, free) = (bikes[0], bikes[1]);
    sim.place_vehicle(taken, OPEN_() + Vec3::Y, 0.0);
    sim.place_vehicle(free, OPEN_() + Vec3::new(4.0, 1.0, 0.0), 0.0);
    let mate = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, 6.0));
    sim.seat_in(mate, taken, Seat::Driver);
    // Nearer the taken one, but in reach of the free one.
    let me = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(1.0, 0.0, 2.0));
    sim.step(5);
    sim.interact(me);
    assert_eq!(sim.seat(me).map(|s| s.vehicle), Some(free));
}

#[test]
fn the_spawn_shield_holds_while_the_trigger_fires_nothing() {
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    sim.step(RESPAWN_TICKS as u32 + 1);
    assert!(sim.health(p).is_alive());
    // Respawned with nothing to shoot: pulling the trigger fires nothing, so the shield stays.
    sim.world().get_mut::<Weapon>(p).unwrap().ammo = 0;
    sim.world().get_mut::<Weapon>(p).unwrap().reserve = 0;
    sim.hold(p, PlayerInput { fire: true, look: sim.get::<Look>(p), ..default() }, 4);
    sim.teleport(enemy, sim.pos(p) + Vec3::new(0.0, 0.0, -10.0));
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.0, 40);
    assert_eq!(sim.health(p).hp, MAX_HEALTH, "still shielded");
}

#[test]
fn pings_off_the_map_are_dropped() {
    use game_server::pings::{PingQueue, QueuedPing};
    let mut sim = Sim::new();
    let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.step(1);
    let pinged = |sim: &Sim| sim.events_where(|e| matches!(e, GameEvent::Pinged { .. })).len();
    for at in [Vec3::NAN, Vec3::splat(f32::INFINITY), Vec3::new(1e7, 0.0, 0.0)] {
        sim.world().resource_mut::<PingQueue>().0.push(QueuedPing { from: p, kind: PingKind::Here, at, target: None });
        sim.step(1);
    }
    assert_eq!(pinged(&sim), 0);
    sim.world().resource_mut::<PingQueue>().0.push(QueuedPing { from: p, kind: PingKind::Here, at: OPEN_(), target: None });
    sim.step(1);
    assert_eq!(pinged(&sim), 1);
}

#[test]
fn the_recon_smg_shreds_up_close_but_fades_with_range() {
    // Fire one magazine at a target `d` metres away; how much damage did it do?
    let burst = |d: f32| {
        let mut sim = Sim::new();
        let recon = sim.spawn_player_on(Team::Cobalt, OPEN_());
        sim.set_class(recon, Class::Recon);
        let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -d));
        sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
        sim.hold(recon, PlayerInput { slot: 2, ..default() }, shared::weapon::SWITCH_TICKS as u32 + 2);
        assert_eq!(sim.get::<Weapon>(recon).kind, shared::weapon::WeaponKind::Smg);
        // Six rounds, aimed at the chest.
        let interval = shared::weapon::WeaponKind::Smg.spec().fire_interval as u32;
        shoot_at(&mut sim, recon, |s| s.pos(target) + Vec3::Y * 1.0, interval * 6 - 1);
        sim.step(30);
        MAX_HEALTH - sim.health(target).hp
    };
    let (close, mid, far) = (burst(8.0), burst(30.0), burst(50.0));
    assert_eq!(close, 6 * 9, "full damage up close");
    assert!(mid < close / 2, "much weaker at 30 m: {mid} vs {close}");
    assert_eq!(far, 0, "out of reach at 50 m");
}

/// The carbine hits as hard as ever up close and fades with range (to 60% by 55 m); the rifle
/// doesn't, so it's the better gun further out.
#[test]
fn the_carbine_fades_with_range_and_the_rifle_doesnt() {
    // Three rounds at a target `d` metres away: the damage done.
    let burst = |class: Class, d: f32| {
        let mut sim = Sim::new();
        let p = sim.spawn_player_on(Team::Cobalt, OPEN_());
        sim.set_class(p, class);
        let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -d));
        sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
        let interval = sim.get::<Weapon>(p).kind.spec().fire_interval as u32;
        shoot_at(&mut sim, p, |s| s.pos(target) + Vec3::Y * 1.0, interval * 3 - 1);
        sim.step(40);
        MAX_HEALTH - sim.health(target).hp
    };
    assert_eq!(burst(Class::Medic, 15.0), 30, "full damage up close");
    let far = burst(Class::Medic, 26.0 + 14.0);
    assert!(far > 0 && far < 30, "weaker at 40 m: {far}");
    assert_eq!(burst(Class::Assault, 15.0), burst(Class::Assault, 40.0), "the rifle doesn't fade");
}

// ---------------------------------------------------------------------------------------------
// The assault's grenade launcher
// ---------------------------------------------------------------------------------------------

fn assault_with_launcher(sim: &mut Sim, at: Vec3) -> Entity {
    let p = sim.spawn_player_on(Team::Cobalt, at);
    sim.set_class(p, Class::Assault);
    sim.hold(p, PlayerInput { slot: 2, ..default() }, shared::weapon::SWITCH_TICKS as u32 + 2);
    assert_eq!(sim.get::<Weapon>(p).kind, shared::weapon::WeaponKind::GrenadeLauncher);
    p
}

/// The pitch to fire a grenade from `shooter`'s eye so it comes down on `point` (searched by
/// flying it, as the server does, over flat ground).
fn lob_to(sim: &mut Sim, shooter: Entity, point: Vec3) -> Look {
    let eye = sim.pos(shooter) + Vec3::Y * shared::movement::EYE_HEIGHT;
    let flat = sim.aim_at(shooter, point);
    let range = (point - eye).with_y(0.0).length();
    let landing = |pitch: f32| {
        let look = Look { yaw: flat.yaw, pitch };
        let (mut pos, mut vel) = shared::weapon::shot_from(sim.pos(shooter), &look, ShotKind::Grenade);
        for _ in 0..640 {
            shared::weapon::step_projectile_tick(&mut pos, &mut vel, ShotKind::Grenade);
            if pos.y <= point.y && vel.y < 0.0 {
                break;
            }
        }
        (pos - eye).with_y(0.0).length()
    };
    let (mut lo, mut hi) = (-0.5f32, 0.7f32);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if landing(mid) < range { lo = mid } else { hi = mid }
    }
    Look { yaw: flat.yaw, pitch: (lo + hi) / 2.0 }
}

/// Fire one grenade with `look`, and let it land.
fn lob(sim: &mut Sim, shooter: Entity, look: Look) {
    sim.hold(shooter, PlayerInput { slot: 2, fire: true, look, ..default() }, 2);
    sim.hold(shooter, PlayerInput { slot: 2, look, ..default() }, 64 * 3);
}

#[test]
fn a_grenade_aimed_with_the_sight_mark_lands_on_target_and_a_direct_hit_kills() {
    let mut sim = Sim::new();
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -25.0));
    let gl = assault_with_launcher(&mut sim, OPEN_());
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    // The sight's 25 m mark: raise the barrel by the arc's angle over the line to the target
    // (at eye level, so standing there it's a direct hit).
    let flat = sim.aim_at(gl, sim.pos(target) + Vec3::Y * shared::movement::EYE_HEIGHT);
    let up = shared::weapon::lob_angle(25.0, shared::weapon::GRENADE_SPEED, shared::weapon::GRENADE_GRAVITY).unwrap();
    lob(&mut sim, gl, Look { yaw: flat.yaw, pitch: flat.pitch + up });
    assert!(!sim.health(target).is_alive(), "a direct hit kills");
    assert_eq!(kills(&sim, KillCause::Grenade), 1);
    let launcher = sim.get::<Weapon>(gl);
    assert_eq!(launcher.ammo + launcher.reserve, 5, "one grenade used: {launcher:?}");
}

#[test]
fn a_near_miss_hurts_but_doesnt_kill() {
    let mut sim = Sim::new();
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -25.0));
    let gl = assault_with_launcher(&mut sim, OPEN_());
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    // On the ground 2 m short of them.
    let short = sim.pos(target) + Vec3::new(0.0, 0.0, 2.0);
    let look = lob_to(&mut sim, gl, short);
    lob(&mut sim, gl, look);
    let hp = sim.health(target).hp;
    assert!(sim.health(target).is_alive() && hp < MAX_HEALTH - 25, "hurt badly, but alive: {hp}");
}

#[test]
fn a_grenade_fired_point_blank_doesnt_go_off() {
    let mut sim = Sim::new();
    let target = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -6.0));
    let gl = assault_with_launcher(&mut sim, OPEN_());
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    let look = sim.aim_at(gl, sim.pos(target) + Vec3::Y * 1.2);
    lob(&mut sim, gl, look);
    assert_eq!(sim.health(target).hp, MAX_HEALTH - shared::weapon::DUD_DAMAGE, "a dud: just the knock");
    assert_eq!(sim.health(gl).hp, MAX_HEALTH, "and no blast");
}

#[test]
fn assault_bots_lob_grenades_at_mid_range() {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 0, shoot: true, ..default() });
    let bot = game_server::bots::spawn_bot(sim.world(), Some(OPEN_()));
    sim.set_class(bot, Class::Assault);
    let team = sim.team(bot);
    // An enemy 30 m away, in front of it (bots face the middle of the map).
    let ahead = (Vec3::ZERO - OPEN_()).with_y(0.0).normalize() * 30.0;
    let enemy = sim.spawn_player_on(team.other(), OPEN_() + ahead);
    let mut lobbed = false;
    for _ in 0..64 * 12 {
        sim.set_input(enemy, PlayerInput::default());
        sim.step(1);
        let world = sim.world();
        lobbed |= world.query::<&game_server::combat::Projectile>().iter(world).any(|p| p.kind == ShotKind::Grenade);
        if lobbed {
            break;
        }
    }
    assert!(lobbed, "should have fired the grenade launcher");
}

/// Whether a bot of `class` on the test range opens fire on someone standing `dist` metres off.
fn bot_fires_at(class: Class, dist: f32) -> bool {
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 0, shoot: true, ..default() });
    let bot = game_server::bots::spawn_bot(sim.world(), Some(OPEN_()));
    sim.set_class(bot, class);
    let team = sim.team(bot);
    // In front of it (bots face the middle of the map), up on a stand so the ground between
    // can't hide them.
    let ahead = (Vec3::ZERO - OPEN_()).with_y(0.0).normalize() * dist;
    let enemy = sim.spawn_player_on(team.other(), OPEN_() + ahead);
    for _ in 0..64 * 6 {
        let at = OPEN_() + ahead;
        sim.teleport(enemy, at.with_y(shared::terrain::height_at(at).max(OPEN_().y) + 6.0));
        sim.set_input(enemy, PlayerInput::default());
        sim.step(1);
        let world = sim.world();
        if world.query::<&game_server::combat::Projectile>().iter(world).next().is_some() {
            return true;
        }
    }
    false
}

/// Bots notice people as far off as their weapon is good for: a recon with a marksman rifle
/// takes on someone 90 m away, a medic with a carbine leaves them be (but not at 50 m).
#[test]
fn bots_see_as_far_as_their_weapon_reaches() {
    assert!(bot_fires_at(Class::Recon, 90.0), "the marksman should take the shot");
    assert!(!bot_fires_at(Class::Medic, 90.0), "too far for a carbine");
    assert!(bot_fires_at(Class::Medic, 50.0), "a carbine's range");
    assert!(bot_fires_at(Class::Assault, 72.0), "a rifle's range");
}

// ---------------------------------------------------------------------------------------------
// Anti-aircraft: lock-on and flares
// ---------------------------------------------------------------------------------------------

/// An Ember gunship hovering 25 m up, 60 m north of the test range; and a Cobalt engineer on the
/// range with the launcher out.
fn aa_setup() -> (Sim, Entity, Entity, Entity) {
    let mut sim = Sim::new();
    // (On the ground there: beyond the test range it isn't flat.)
    let at = OPEN_() + Vec3::new(0.0, 0.0, -60.0);
    let (pilot, ship) = crewed(&mut sim, Vehicle::Gunship, Team::Ember, at.with_y(shared::terrain::height_at(at)), 0.0);
    sim.hold(pilot, PlayerInput { jump: true, ..default() }, 64 * 2);
    sim.set_input(pilot, PlayerInput::default());
    let eng = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(eng, Class::Engineer);
    sim.step(SPAWN_SHIELD_TICKS as u32 + 1);
    sim.hold(eng, PlayerInput { slot: 2, ..default() }, shared::weapon::SWITCH_TICKS as u32 + 2);
    (sim, pilot, ship, eng)
}

/// Hold the launcher on `target` for `ticks` (re-aiming every tick), firing on the last if `fire`.
fn track(sim: &mut Sim, eng: Entity, target: Entity, ticks: u32, fire: bool) {
    for i in 0..ticks {
        let look = sim.aim_at(eng, sim.vehicle_pose(target).0);
        sim.set_input(eng, PlayerInput { slot: 2, fire: fire && i + 1 == ticks, look, ..default() });
        sim.step(1);
    }
    let look = sim.get::<Look>(eng);
    sim.set_input(eng, PlayerInput { slot: 2, look, ..default() });
}

#[test]
fn a_locked_missile_hunts_down_a_gunship() {
    use shared::lockon::{LOCK_TICKS, LockOn};
    let (mut sim, pilot, ship, eng) = aa_setup();
    track(&mut sim, eng, ship, LOCK_TICKS as u32 / 2, false);
    assert!(!sim.get::<LockOn>(eng).locked(), "not yet");
    track(&mut sim, eng, ship, LOCK_TICKS as u32 / 2 + 2, false);
    assert!(sim.get::<LockOn>(eng).locked(), "{:?}", sim.get::<LockOn>(eng));
    let hull = sim.hull(ship);
    track(&mut sim, eng, ship, 1, true);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::MissileFired { .. })).len(), 1);
    // The gunship slides sideways; the missile follows it in.
    sim.hold(pilot, PlayerInput { strafe: 1, ..default() }, 64 * 3);
    let hit = hull - sim.hull(ship);
    assert!(hit >= ShotKind::Missile.spec().vehicle_damage, "missile damage {hit}");
}

#[test]
fn only_enemy_crewed_aircraft_can_be_locked() {
    use shared::lockon::{LOCK_TICKS, LockOn};
    // A friendly gunship: no lock.
    let (mut sim, pilot, ship, eng) = aa_setup();
    sim.world().entity_mut(pilot).insert(Team::Cobalt);
    track(&mut sim, eng, ship, LOCK_TICKS as u32 + 5, false);
    assert!(sim.get::<LockOn>(eng).target.is_none(), "friendly");
    // An enemy Wasp skimming the ground: no lock.
    let mut sim = Sim::new();
    let (_, wasp) = crewed(&mut sim, Vehicle::Bike, Team::Ember, OPEN_() + Vec3::new(0.0, 0.0, -40.0), 0.0);
    let eng = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_class(eng, Class::Engineer);
    sim.hold(eng, PlayerInput { slot: 2, ..default() }, shared::weapon::SWITCH_TICKS as u32 + 2);
    track(&mut sim, eng, wasp, LOCK_TICKS as u32 + 5, false);
    assert!(sim.get::<LockOn>(eng).target.is_none(), "a low Wasp");
}

#[test]
fn flares_break_the_lock_and_shake_off_the_missile() {
    use shared::lockon::{LOCK_TICKS, LockOn};
    let (mut sim, pilot, ship, eng) = aa_setup();
    track(&mut sim, eng, ship, LOCK_TICKS as u32 + 2, false);
    let hull = sim.hull(ship);
    track(&mut sim, eng, ship, 1, true);
    // The pilot hears it coming and drops flares.
    sim.hold(pilot, PlayerInput { flares: true, ..default() }, 4);
    // (Long enough for the missile to have arrived, short of the flares' burn: 2 of its 3 s.)
    sim.hold(pilot, PlayerInput { strafe: 1, ..default() }, 64 * 2);
    assert_eq!(sim.hull(ship), hull, "the missile should have been decoyed");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::MissileLost { flares: true, .. })).len(), 1);
    // While they burn, no lock builds.
    track(&mut sim, eng, ship, 20, false);
    assert!(!sim.get::<LockOn>(eng).locked() && sim.get::<LockOn>(eng).progress == 0, "{:?}", sim.get::<LockOn>(eng));
    // They're spent for a while: pressing X again does nothing.
    let flares = sim.events_where(|e| matches!(e, GameEvent::FlaresDropped { .. })).len();
    sim.hold(pilot, PlayerInput { flares: true, ..default() }, 4);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::FlaresDropped { .. })).len(), flares);
}


// ---------------------------------------------------------------------------------------------
// Navigation, walked for real
// ---------------------------------------------------------------------------------------------

/// Walk `p` with the real movement code along the navigation grid's way to `to` (a control point's
/// flow field, or a searched path to a spot), jumping where it says; true if it gets there in
/// `secs`.
fn walk_nav(sim: &mut Sim, p: Entity, to: Option<usize>, spot: Vec3, secs: f32) -> bool {
    let nav = shared::nav::nav();
    let path: Vec<(Vec3, bool)> = match to {
        Some(_) => Vec::new(),
        None => {
            let (a, b) = (nav.node_at(sim.pos(p)).unwrap(), nav.node_at(spot).unwrap());
            let nodes = nav.path(a, b, 200_000).expect("a path");
            nodes.windows(2).map(|w| (nav.nodes[w[1] as usize].pos, nav.is_jump(w[0], w[1]))).collect()
        }
    };
    let mut k = 0;
    for _ in 0..(secs * 64.0) as u32 {
        let pos = sim.pos(p);
        // (A control point's goal is the ground round its middle, which may be in a house.)
        let arrived = match to {
            Some(i) => nav.node_at(pos).is_some_and(|n| shared::nav::fields().direct[i].dist[n as usize] == 0.0),
            None => (pos - spot).xz().length() < 1.5 && (pos.y - spot.y).abs() < 1.0,
        };
        if arrived {
            return true;
        }
        let (target, jump) = match to {
            Some(i) => nav.waypoint(&shared::nav::fields().direct[i], pos, 3).unwrap(),
            None => {
                while k + 1 < path.len() && (path[k].0 - pos).xz().length() < 0.8 && (path[k].0.y - pos.y).abs() < 1.0 {
                    k += 1;
                }
                path[k]
            }
        };
        let d = (target - pos).with_y(0.0);
        let look = Look { yaw: (-d.x).atan2(-d.z), pitch: 0.0 };
        sim.set_input(p, PlayerInput { forward: 1, jump, look, ..default() });
        sim.step(1);
    }
    false
}

#[test]
fn soldiers_can_walk_the_navigation_routes() {
    let mut sim = Sim::new();
    let points = shared::conquest::points();
    // From Cobalt's base to C, over the river by the bridge.
    let p = sim.spawn_player_on(Team::Cobalt, points[0].pos);
    assert!(walk_nav(&mut sim, p, Some(2), points[2].pos, 60.0), "didn't get to C: at {}", sim.pos(p));
    // Up the comms mast's stair to its lookout.
    let mast = shared::map::map().structures.iter().find(|s| s.kind == shared::map::StructureKind::Mast).unwrap();
    let g = shared::terrain::height(mast.x, mast.z);
    let top = Vec3::new(mast.x, g, mast.z) + shared::level::turned(Vec3::new(-2.0, 12.0, -2.0), mast.rot);
    sim.teleport(p, Vec3::new(mast.x + 8.0, shared::terrain::height(mast.x + 8.0, mast.z), mast.z));
    assert!(walk_nav(&mut sim, p, None, top, 40.0), "didn't get up the mast: at {}", sim.pos(p));
    // Onto a hangar catwalk.
    let hangar = shared::map::map().structures.iter().find(|s| s.kind == shared::map::StructureKind::Hangar).unwrap();
    let g = shared::terrain::height(hangar.x, hangar.z);
    let walk = Vec3::new(hangar.x, g, hangar.z) + shared::level::turned(Vec3::new(4.0, 4.0, 7.8), hangar.rot);
    sim.teleport(p, Vec3::new(hangar.x, g, hangar.z) + shared::level::turned(Vec3::new(-16.0, 0.0, 0.0), hangar.rot));
    assert!(walk_nav(&mut sim, p, None, walk, 40.0), "didn't get onto the catwalk: at {}", sim.pos(p));
}

#[test]
fn the_buggy_hops_over_a_hab() {
    // The hab south-east of the middle point: a one-storey prefab (3 m), x 6..18 at z = -26.
    // Come at it along +X and hop 12 m short of it.
    let mut sim = Sim::new();
    let (near, far, z) = (6.0, 18.0, -26.0);
    let start = Vec3::new(-30.0, 0.0, z);
    let start = start.with_y(shared::terrain::height(start.x, start.z) + 1.0);
    let east = -std::f32::consts::FRAC_PI_2;
    let (driver, buggy) = crewed(&mut sim, Vehicle::Buggy, Team::Cobalt, start, east);
    let go = PlayerInput { forward: 1, sprint: true, look: Look { yaw: east, pitch: 0.0 }, ..default() };
    for _ in 0..640 {
        sim.set_input(driver, go.clone());
        sim.step(1);
        if sim.vehicle_pose(buggy).0.x > near - 12.0 {
            break;
        }
    }
    // Its roof (it has doors in both ends on this line: the buggy must go over, not through).
    let roof = shared::level::blocks()
        .into_iter()
        .filter(|b| (b.center.x - 12.0).abs() < 6.0 && (b.center.z - z).abs() < 3.0)
        .map(|b| b.center.y + b.half_size.y)
        .fold(f32::MIN, f32::max);
    sim.hold(driver, PlayerInput { jump: true, ..go.clone() }, 2);
    let mut lowest = f32::MAX;
    for _ in 0..192 {
        sim.set_input(driver, PlayerInput { forward: 0, ..go.clone() });
        sim.step(1);
        let p = sim.vehicle_pose(buggy).0;
        if (near..=far).contains(&p.x) {
            lowest = lowest.min(p.y - BUGGY_HALF.y - roof);
        }
    }
    let (pos, _, _) = sim.vehicle_pose(buggy);
    assert!(lowest > 0.3, "went through, not over: {lowest} m above the roof");
    assert!(pos.x > far + 2.0, "didn't get over the hab: {pos}");
    assert!((pos.z - z).abs() < 4.0, "knocked sideways: {pos}");
}

// --- The admin page's controls (game_server::admin) ---

fn bots_per_team(sim: &mut Sim) -> [usize; 2] {
    let mut q = sim.world().query_filtered::<&Team, With<game_server::bots::Bot>>();
    let mut n = [0; 2];
    for t in q.iter(sim.world()) {
        n[t.index()] += 1;
    }
    n
}

#[test]
fn the_admin_adds_and_removes_bots_keeping_the_teams_even() {
    let mut sim = Sim::new();
    let me = sim.spawn_player_on(Team::Cobalt, OPEN_());
    game_server::admin::set_bot_count(sim.world(), 7);
    sim.step(64);
    // 7 bots and one person: four a side.
    assert_eq!(bots_per_team(&mut sim), [3, 4]);

    game_server::admin::set_bot_count(sim.world(), 3);
    // One person and three bots: two a side, so the bots go 1 - 2.
    assert_eq!(bots_per_team(&mut sim), [1, 2]);
    assert!(sim.exists(me));
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::PlayerLeft { .. })).len(), 4);
    // The game carries on without the ones taken away (nothing still pointing at them).
    sim.step_secs(10.0);
    game_server::admin::set_bot_count(sim.world(), 0);
    sim.step_secs(2.0);
    assert_eq!(bots_per_team(&mut sim), [0, 0]);
}

#[test]
fn the_admin_changes_bot_settings_and_rejects_bad_values() {
    use serde_json::json;
    let mut sim = Sim::new();
    let ok = game_server::admin::apply_settings(
        sim.world(),
        &json!({"bots": 2, "bot_skill": 5, "bots_shoot": true, "bots_move": "strafe", "tickets": 40}),
    );
    assert_eq!(ok, Ok(()));
    let s = sim.world().resource::<game_server::bots::BotSettings>().clone();
    assert_eq!((s.count, s.skill, s.shoot, s.strafe_only), (2, 5, true, true));
    assert_eq!(sim.world().resource::<game_server::conquest::ConquestSettings>().tickets, 40);
    assert_eq!(bots_per_team(&mut sim), [1, 1]);

    for bad in [json!({"bot_skill": 9}), json!({"bots": 500}), json!({"tickets": 0}), json!({"bots_move": "fly"})] {
        assert!(game_server::admin::apply_settings(sim.world(), &bad).is_err(), "{bad}");
    }
    // Nothing applied from a request with a bad value in it.
    assert!(game_server::admin::apply_settings(sim.world(), &json!({"bots": 6, "bot_skill": 0})).is_err());
    assert_eq!(bots_per_team(&mut sim), [1, 1]);
}

#[test]
fn the_admin_restarts_the_round_with_the_new_tickets() {
    let mut sim = Sim::new();
    let me = sim.spawn_player_on(Team::Cobalt, OPEN_());
    sim.set_point('C', Some(Team::Cobalt));
    sim.match_state_mut().tickets = [12, 30];
    sim.world().resource_mut::<game_server::conquest::ConquestSettings>().tickets = 75;
    game_server::admin::restart_round(sim.world());
    sim.step(2);
    let m = sim.match_state();
    assert!(m.live());
    assert_eq!(m.tickets, [75, 75]);
    assert_eq!(sim.point('C').owner, None, "points reset");
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::RoundStarted)).len(), 1);
    assert!(sim.exists(me));
    // Only once.
    sim.step(64);
    assert_eq!(sim.events_where(|e| matches!(e, GameEvent::RoundStarted)).len(), 1);
}

#[test]
fn the_admin_tells_clients_the_new_map_before_restarting() {
    let mut sim = Sim::new();
    assert!(game_server::admin::change_map(sim.world(), "nowhere").is_err());
    assert!(game_server::admin::change_map(sim.world(), shared::map::selected()).is_err());
    assert_eq!(game_server::admin::change_map(sim.world(), "atoll"), Ok(()));
    let mut q = sim.world().query::<&shared::map::MapName>();
    let names: Vec<String> = q.iter(sim.world()).map(|n| n.0.clone()).collect();
    assert_eq!(names, ["atoll"]);
    assert!(sim.world().contains_resource::<game_server::admin::PendingMapChange>());
    assert!(game_server::admin::change_map(sim.world(), "narrows").is_err(), "one at a time");
}

#[test]
fn you_cant_spawn_at_a_point_with_an_enemy_waiting_just_outside_it() {
    let mut sim = Sim::new();
    sim.set_point('D', Some(Team::Ember));
    let d = points()[3];
    let p = sim.spawn_player_on(Team::Ember, OPEN_());
    let enemy = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, -12.0));
    // Outside D's zone, but close.
    let out = d.pos + Vec3::new(d.radius + 8.0, 0.0, 0.0);
    let lurker = sim.spawn_player_on(Team::Cobalt, out.with_y(shared::terrain::height(out.x, out.z)));
    sim.step(2);
    assert!(!sim.point('D').attacked, "not in the zone");
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    shoot_at(&mut sim, enemy, |s| s.pos(p) + Vec3::Y * 1.6, 90);
    sim.set_input(p, PlayerInput { spawn_at: 4, ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    assert!(sim.health(p).is_alive());
    assert!((sim.pos(p) - d.pos).with_y(0.0).length() > shared::conquest::SPAWN_CLEAR_RADIUS, "spawned next to the lurker: {}", sim.pos(p));

    // Once they've gone, D is open again.
    sim.teleport(lurker, OPEN_() + Vec3::new(0.0, 0.0, 20.0));
    let p2 = sim.spawn_player_on(Team::Ember, OPEN_() + Vec3::new(4.0, 0.0, 0.0));
    sim.set_input(p2, PlayerInput { spawn_at: 4, ..default() });
    sim.step(SPAWN_SHIELD_TICKS as u32 + 2);
    shoot_at(&mut sim, enemy, |s| s.pos(p2) + Vec3::Y * 1.6, 90);
    sim.set_input(p2, PlayerInput { spawn_at: 4, ..default() });
    sim.step(RESPAWN_TICKS as u32 + 2);
    assert!((sim.pos(p2) - d.pos).with_y(0.0).length() < d.radius + 2.0, "D should be open again: {}", sim.pos(p2));
}

/// Trees (Highlands): the trunk stops shots, and a couple of shells bring the whole of it down.
#[test]
fn trees_stop_shots_and_can_be_felled() {
    use shared::level::PALETTE_TRUNK;
    let blocks = shared::movement::level_blocks();
    let (root, trunk) = blocks
        .iter()
        .enumerate()
        .find(|(_, b)| b.palette == PALETTE_TRUNK && b.bottom() < shared::terrain::height(b.center.x, b.center.z))
        .expect("a tree on the map");
    let pieces: Vec<usize> = (0..blocks.len()).filter(|i| blocks[*i].palette == PALETTE_TRUNK && blocks[*i].center.xz() == trunk.center.xz()).collect();
    assert!(pieces.contains(&root) && pieces.len() > 1, "a tall trunk is in pieces");
    let at = trunk.center.with_y(shared::terrain::height_at(trunk.center) + 1.2);
    let (a, b) = (at + Vec3::X * 1.5, at - Vec3::X * 1.5);

    let mut sim = Sim::new();
    let me = sim.spawn_player(OPEN_());
    assert!(shared::weapon::level_hit(a, b, &rubble(&mut sim)).is_some(), "it should stop a shot");
    for _ in 0..4 {
        blast(&mut sim, me, at + Vec3::X * 0.7, 0, 0.0, ShotKind::Shell.spec().wreck);
        sim.step(2);
    }
    let after = rubble(&mut sim);
    assert!(pieces.iter().all(|i| after.is_destroyed(*i)), "the top comes down with the foot");
    assert!(shared::weapon::level_hit(a, b, &after).is_none());
}

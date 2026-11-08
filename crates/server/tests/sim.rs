//! Gameplay tests against the real server logic, run in-process with no network (see `sim.rs`).
//! Each test simulates several seconds of game time in a fraction of a second.

use bevy::prelude::*;
use game_server::events::GameEvent;
use game_server::combat::SPAWN_SHIELD_TICKS;
use game_server::sim::Sim;
use shared::classes::{Class, Gadget, JET_FUEL};
use shared::conquest::{CAPTURE_SECS, Team, points};
use shared::protocol::*;
use shared::vehicle::{BUGGY_MAX_HEALTH, Seat, Vehicle};
use shared::weapon::{BODY_DAMAGE, MAX_HEALTH, RESPAWN_TICKS};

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
        let expected = if kind.is_aircraft() { -0.05..0.1 } else { 0.4..0.9 };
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
            !shared::movement::collides_with_level(*p) && shared::weapon::level_hit(eye, target).is_none()
        })
        .expect("no clear firing spot")
}

/// A player standing next to the buggy at Cobalt's base, and the buggy.
fn player_by_buggy(sim: &mut Sim) -> (Entity, Entity) {
    sim.step_secs(1.0); // Let the buggies settle.
    let v = sim.vehicle_near(Vehicle::Buggy, points()[0].pos);
    let (vpos, ..) = sim.vehicle_pose(v);
    let p = sim.spawn_player_on(Team::Cobalt, vpos.with_y(0.0) + Vec3::new(-2.0, 0.0, 0.0));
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
    assert_eq!(sim.seat(gunner).map(|s| (s.vehicle, s.seat)), Some((v, Seat::Gunner)));
    // A third doesn't fit.
    let third = sim.spawn_player_on(Team::Cobalt, sim.pos(driver) - Vec3::Z * 0.5);
    sim.interact(third);
    assert!(sim.seat(third).is_none());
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
fn the_team_holding_fewer_points_bleeds() {
    let mut sim = Sim::new();
    let start = sim.match_state().tickets;
    // Ember holds B, C and D as well as their base: 4 vs 1.
    for p in ['B', 'C', 'D'] {
        sim.set_point(p, Some(Team::Ember));
    }
    sim.step_secs(shared::conquest::BLEED_SECS * 2.0 + 0.1);
    let after = sim.match_state().tickets;
    assert_eq!(after[0], start[0] - 6, "Cobalt bleeds 3 per interval");
    assert_eq!(after[1], start[1]);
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
fn mines_blow_up_enemy_vehicles_but_ignore_infantry() {
    let mut sim = Sim::new();
    let (driver, v) = player_by_buggy(&mut sim);
    sim.place_vehicle(v, OPEN_() + Vec3::new(0.0, 1.2, 15.0), 0.0);
    let engineer = sim.spawn_player_on(Team::Ember, OPEN_());
    sim.set_class(engineer, Class::Engineer);
    sim.hold(engineer, PlayerInput { gadget: true, ..default() }, 2);
    sim.step(2);
    // Walk off the mine, and have an enemy soldier walk over it: nothing happens.
    sim.teleport(engineer, OPEN_() + Vec3::new(8.0, 0.0, 0.0));
    let walker = sim.spawn_player_on(Team::Cobalt, OPEN_() + Vec3::new(0.0, 0.0, 2.0));
    sim.hold(walker, PlayerInput { forward: 1, look: Look::default(), ..default() }, 40);
    assert!(sim.health(walker).is_alive());
    assert!(sim.events_where(|e| matches!(e, GameEvent::VehicleHit { .. })).is_empty());

    // Drive the (enemy-crewed) buggy over it.
    sim.seat_in(driver, v, Seat::Driver);
    sim.hold(driver, PlayerInput { forward: 1, look: Look::default(), ..default() }, 96);
    let lost = shared::vehicle::BUGGY_MAX_HEALTH - sim.try_get::<shared::vehicle::VehicleHealth>(v).map_or(0, |h| h.0);
    assert!(lost >= 250, "the mine should have done most of its 300: lost {lost}");
}

#[test]
fn engineers_repair_vehicles() {
    let mut sim = Sim::new();
    let (eng, v) = player_by_buggy(&mut sim);
    sim.set_class(eng, Class::Engineer);
    sim.set_hull(v, 100);
    sim.hold(eng, PlayerInput { gadget: true, ..default() }, 64);
    assert!(sim.hull(v) >= 160, "repaired to {}", sim.hull(v));
    assert_eq!(sim.get::<Gadget>(eng).charges, shared::classes::MINES, "repairing doesn't plant mines");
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
    // The objectives are a good 20 s run from the bases.
    sim.step_secs(75.0);
    // Without shooting, bots capture: more than just the nearest point each way should have
    // changed hands (flankers go for the second one).
    let captured = sim.events_where(|e| matches!(e, GameEvent::PointCaptured { .. })).len();
    assert!(captured >= 3, "only {captured} captures");
}

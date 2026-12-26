//! Simulation tests of bots playing together: following a person, helping them, doing what they
//! ping, and squads keeping together.

use bevy::prelude::*;
use game_server::bots::{Bot, BotSettings, Hit, Hits, MAX_ESCORTS, Orders, spawn_bot};
use game_server::sim::Sim;
use shared::classes::Class;
use shared::conquest::{Team, points};
use shared::protocol::*;
use shared::vehicle::{Seat, Vehicle};

/// A person on Cobalt at the test range with `n` Cobalt bots about them, past spawn protection.
fn with_mates(n: usize, class: Class) -> (Sim, Entity, Vec<Entity>) {
    let mut sim = Sim::with_bots(BotSettings { count: 0, shoot: true, ..default() });
    let range = shared::map::test_range();
    let person = sim.spawn_player_on(Team::Cobalt, range);
    let mut mates = Vec::new();
    while mates.len() < n {
        let b = spawn_bot(sim.world(), Some(range + Vec3::new(4.0 + mates.len() as f32 * 2.0, 0.0, 6.0)));
        if sim.team(b) == Team::Cobalt {
            sim.set_class(b, class);
            mates.push(b);
        } else {
            // (Far off, out of it: here only to keep the teams even.)
            sim.set_input(b, PlayerInput::default());
            sim.teleport(b, points()[4].pos);
        }
    }
    let world = sim.world();
    let others: Vec<Entity> = world.query_filtered::<Entity, With<Bot>>().iter(world).filter(|b| !mates.contains(b)).collect();
    for o in others {
        world.despawn(o);
    }
    sim.step(2);
    (sim, person, mates)
}

fn following(sim: &mut Sim, person: Entity, mates: &[Entity]) -> Vec<Entity> {
    mates.iter().copied().filter(|m| sim.world().get::<Bot>(*m).unwrap().following == Some(person)).collect()
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    (a - b).with_y(0.0).length()
}

/// Keep someone looking about (so they count as being there).
fn fidget(sim: &mut Sim, person: Entity, secs: u32) {
    for i in 0..secs * 2 {
        let look = Look { yaw: i as f32 * 0.02, pitch: 0.0 };
        sim.hold(person, PlayerInput { look, ..default() }, 32);
    }
}

#[test]
fn a_couple_of_bots_follow_a_person() {
    let (mut sim, person, mates) = with_mates(6, Class::Assault);
    let ours = following(&mut sim, person, &mates);
    assert_eq!(ours.len(), MAX_ESCORTS);
    // Off for a run: they keep up, without treading on them (or each other).
    let start = sim.pos(person);
    let look = Look { yaw: shared::level::yaw_towards_center(start), pitch: 0.0 };
    let (mut far, mut n) = (0.0, 0);
    for t in 0..64 * 6 {
        sim.hold(person, PlayerInput { forward: 1, look, ..default() }, 1);
        if t > 128 {
            for o in &ours {
                far += flat(sim.pos(*o), sim.pos(person));
                n += 1;
            }
        }
    }
    assert!(flat(start, sim.pos(person)) > 25.0, "{}", flat(start, sim.pos(person)));
    assert!(far / (n as f32) < 11.0, "on average {} m off", far / n as f32);
    // Stopped: they stop near them, apart, and stay the same ones.
    fidget(&mut sim, person, 5);
    let at: Vec<Vec3> = ours.iter().map(|o| sim.pos(*o)).collect();
    for a in &at {
        assert!((1.5..12.0).contains(&flat(*a, sim.pos(person))), "{a} {}", sim.pos(person));
    }
    assert!(flat(at[0], at[1]) > 3.0, "{at:?}");
    assert_eq!(following(&mut sim, person, &mates), ours);
    // The rest got on with the game.
    let gone = mates.iter().filter(|m| !ours.contains(m) && flat(sim.pos(**m), start) > 40.0).count();
    assert!(gone >= 3, "{gone}");
}

#[test]
fn nobody_follows_someone_who_isnt_there() {
    let (mut sim, person, mates) = with_mates(4, Class::Assault);
    assert_eq!(following(&mut sim, person, &mates).len(), MAX_ESCORTS);
    sim.step_secs(42.0);
    assert!(following(&mut sim, person, &mates).is_empty());
}

/// Joining a match with everyone already off at the front: whoever dies comes back to them.
#[test]
fn a_bot_respawns_with_someone_on_their_own() {
    let (mut sim, person, mates) = with_mates(2, Class::Assault);
    let base = points()[shared::conquest::home_point(Team::Cobalt)].pos;
    for m in &mates {
        sim.teleport(*m, points()[2].pos);
    }
    sim.teleport(person, base + Vec3::new(3.0, 0.0, 3.0));
    fidget(&mut sim, person, 2);
    assert!(following(&mut sim, person, &mates).is_empty(), "too far off");
    sim.world().get_mut::<Health>(mates[0]).unwrap().hp = 0;
    sim.world().get_mut::<Health>(mates[0]).unwrap().respawn_in = 32;
    fidget(&mut sim, person, 5);
    assert_eq!(following(&mut sim, person, &mates), [mates[0]]);
    assert!(flat(sim.pos(mates[0]), sim.pos(person)) < 14.0);
}

#[test]
fn a_person_never_gets_all_of_a_small_team() {
    let (mut sim, person, mates) = with_mates(2, Class::Assault);
    assert_eq!(following(&mut sim, person, &mates).len(), 1);
}

#[test]
fn a_medic_patches_up_whoever_it_follows() {
    let (mut sim, person, _) = with_mates(1, Class::Medic);
    sim.world().get_mut::<Health>(person).unwrap().hp = 25;
    let spare = sim.get::<Weapon>(person).reserve;
    sim.world().get_mut::<Weapon>(person).unwrap().reserve = 0;
    fidget(&mut sim, person, 14);
    assert_eq!(sim.health(person).hp, 100);
    assert!(sim.get::<Weapon>(person).reserve * 3 > spare, "should have been given magazines");
}

#[test]
fn followers_turn_on_whoever_shoots_their_person() {
    let (mut sim, person, mates) = with_mates(1, Class::Assault);
    fidget(&mut sim, person, 4);
    let bot = mates[0];
    // Behind the bot, wherever it's looking, and too far off to hear.
    let facing = shared::weapon::look_direction(&sim.get::<Look>(bot)).with_y(0.0).normalize();
    let at = sim.pos(bot) - facing * 20.0;
    let at = at.with_y(shared::terrain::height_at(at));
    let enemy = sim.spawn_player_on(Team::Ember, at);
    sim.world().resource_mut::<Hits>().0.push(Hit { victim: person, attacker: enemy, from: at + Vec3::Y * 1.1 });
    let mut fought = false;
    for _ in 0..64 * 3 {
        sim.step(1);
        fought |= sim.world().get::<Bot>(bot).unwrap().fighting();
    }
    assert!(fought);
}

#[test]
fn followers_do_what_their_person_pings() {
    let (mut sim, person, mates) = with_mates(4, Class::Assault);
    let ours = following(&mut sim, person, &mates);
    // Over there.
    let at = sim.pos(person) + Vec3::new(-14.0, 0.0, 12.0);
    let at = at.with_y(shared::terrain::height_at(at));
    sim.world().resource_mut::<Orders>().ping(person, Team::Cobalt, PingKind::Here, at, None);
    fidget(&mut sim, person, 5);
    for o in &ours {
        assert!(flat(sim.pos(*o), at) < 4.0, "{} from there", flat(sim.pos(*o), at));
    }
    // Take that point (the last order's forgotten).
    let c = 2;
    sim.world().resource_mut::<Orders>().ping(person, Team::Cobalt, PingKind::Attack(c as u8), points()[c].pos, None);
    let before: Vec<f32> = ours.iter().map(|o| flat(sim.pos(*o), points()[c].pos)).collect();
    fidget(&mut sim, person, 4);
    for (o, before) in ours.iter().zip(before) {
        assert_eq!(sim.world().get::<Bot>(*o).unwrap().goal, c);
        assert!(flat(sim.pos(*o), points()[c].pos) < before - 15.0);
    }
    // It lapses, and they come back if they're still about.
    assert!(following(&mut sim, person, &mates) == ours);
}

#[test]
fn a_follower_rides_along_and_gets_out_too() {
    let (mut sim, person, mates) = with_mates(1, Class::Assault);
    let bot = mates[0];
    let at = sim.pos(person) + Vec3::new(0.0, 1.0, -8.0);
    let base = points()[shared::conquest::home_point(Team::Cobalt)].pos;
    let buggy = sim.vehicle_near(Vehicle::Buggy, base);
    sim.place_vehicle(buggy, at, 0.0);
    fidget(&mut sim, person, 1);
    sim.seat_in(person, buggy, Seat::Driver);
    fidget(&mut sim, person, 6);
    assert_eq!(sim.seat(bot).map(|s| s.vehicle), Some(buggy), "should have got in");
    sim.interact(person);
    assert!(sim.seat(person).is_none());
    fidget(&mut sim, person, 4);
    assert!(sim.seat(bot).is_none(), "should have got out");
    assert_eq!(following(&mut sim, person, &mates), [bot]);
}

/// Without people, a team goes about in threes, not strung out all over the map.
#[test]
fn squads_go_in_together() {
    let mut sim = Sim::with_bots(BotSettings { count: 16, shoot: false, ..default() });
    let bots: Vec<Entity> = {
        let world = sim.world();
        world.query_filtered::<Entity, With<Bot>>().iter(world).collect()
    };
    let (mut together, mut n) = (0, 0);
    for _ in 0..60 {
        sim.step(64);
        for (i, b) in bots.iter().enumerate() {
            // (Spawned in order, the teams taking turns: six to a pair of squads.)
            let mates = bots.iter().enumerate().filter(|(j, _)| *j != i && j / 6 == i / 6 && j % 2 == i % 2);
            if sim.seat(*b).is_some() {
                continue;
            }
            let on_foot: Vec<Entity> = mates.map(|(_, m)| *m).filter(|m| sim.seat(*m).is_none()).collect();
            if on_foot.is_empty() {
                continue;
            }
            let goal = |sim: &mut Sim, b| sim.world().get::<Bot>(b).unwrap().goal;
            let mine = goal(&mut sim, *b);
            n += 1;
            together += usize::from(on_foot.iter().any(|m| goal(&mut sim, *m) == mine && flat(sim.pos(*m), sim.pos(*b)) < 30.0));
        }
    }
    assert!(together * 10 > n * 7, "with someone from its squad {together} times of {n}");
}

//! Simulation tests of how bots deal with enemies: ones they can't see (any more), fights they're
//! losing, and ganging up on a person.

use bevy::prelude::*;
use game_server::bots::{Bot, BotSettings, MAX_ON_HUMAN, spawn_bot};
use game_server::sim::Sim;
use shared::classes::Class;
use shared::conquest::points;
use shared::level::NO_RUBBLE;
use shared::protocol::*;
use shared::weapon::{level_hit, look_direction};

/// A server with one bot at `at`, able to shoot, past its spawn protection.
fn one_bot(at: Vec3, class: Class) -> (Sim, Entity) {
    nth_bot(at, class, 0)
}

/// The same, but the server's bot number `nth` (they have different characters).
fn nth_bot(at: Vec3, class: Class, nth: usize) -> (Sim, Entity) {
    let mut sim = Sim::with_bots(BotSettings { count: 0, shoot: true, ..default() });
    for _ in 0..nth {
        let other = spawn_bot(sim.world(), Some(at));
        sim.world().despawn(other);
    }
    let bot = spawn_bot(sim.world(), Some(at));
    sim.set_class(bot, class);
    sim.step_secs(2.5);
    sim.teleport(bot, at);
    (sim, bot)
}

fn mood(sim: &mut Sim, bot: Entity) -> &'static str {
    sim.world().get::<Bot>(bot).unwrap().mood()
}

fn facing(sim: &Sim, bot: Entity) -> Vec3 {
    look_direction(&sim.get::<Look>(bot)).with_y(0.0).normalize()
}

/// Where someone `dist` metres behind the bot stands.
fn behind(sim: &Sim, bot: Entity, dist: f32) -> Vec3 {
    let at = sim.pos(bot) - facing(sim, bot) * dist;
    at.with_y(shared::terrain::height_at(at))
}

#[test]
fn a_bot_shot_from_behind_turns_round() {
    let (mut sim, bot) = one_bot(shared::map::test_range(), Class::Medic);
    let at = behind(&sim, bot, 20.0);
    let team = sim.team(bot).other();
    let enemy = sim.spawn_player_on(team, at);
    let there = |sim: &Sim| facing(sim, bot).dot((sim.pos(enemy) - sim.pos(bot)).with_y(0.0).normalize());
    assert!(there(&sim) < -0.9);
    // One shot at its back. It isn't instant, but it comes round and fights.
    let target = sim.pos(bot) + Vec3::Y * 1.1;
    let look = sim.aim_at(enemy, target);
    sim.hold(enemy, PlayerInput { fire: true, look, ..default() }, 2);
    let hp = sim.health(bot).hp;
    sim.step(6);
    assert!(there(&sim) < 0.0, "nobody turns round that fast");
    sim.step_secs(1.0);
    assert!(sim.health(bot).hp < 100, "should have been hit ({hp})");
    assert!(there(&sim) > 0.8, "should have turned to face them: {}", there(&sim));
    assert_eq!(mood(&mut sim, bot), "fight");
}

#[test]
fn a_bot_that_loses_someone_watches_goes_to_look_and_gives_up() {
    let (mut sim, bot) = one_bot(shared::map::test_range(), Class::Medic);
    let ahead = facing(&sim, bot);
    let at = sim.pos(bot) + ahead * 22.0;
    let at = at.with_y(shared::terrain::height_at(at));
    let team = sim.team(bot).other();
    let enemy = sim.spawn_player_on(team, at);
    sim.step_secs(0.4);
    assert_eq!(mood(&mut sim, bot), "fight");
    // Gone (to the far side of the map).
    sim.teleport(enemy, points()[shared::conquest::home_point(team)].pos);
    let mut moods = Vec::new();
    let mut nearest = f32::MAX;
    for _ in 0..64 * 12 {
        sim.step(1);
        let m = mood(&mut sim, bot);
        if moods.last() != Some(&m) {
            moods.push(m);
        }
        nearest = nearest.min(sim.pos(bot).distance(at));
        if m.is_empty() {
            break;
        }
    }
    assert_eq!(moods, ["hold", "search", ""]);
    assert!(nearest < 7.0, "went to look: {nearest}");
}

#[test]
fn a_bot_hears_gunfire() {
    let (mut sim, bot) = one_bot(shared::map::test_range(), Class::Medic);
    let at = behind(&sim, bot, 25.0);
    let team = sim.team(bot).other();
    let enemy = sim.spawn_player_on(team, at);
    // Shooting at the sky, not at it.
    let look = Look { yaw: 0.0, pitch: 1.4 };
    let mut fought = false;
    for _ in 0..64 * 2 {
        sim.hold(enemy, PlayerInput { fire: true, look, ..default() }, 1);
        fought |= mood(&mut sim, bot) == "fight";
    }
    assert!(fought, "should have looked round and seen them");
}

#[test]
fn a_badly_hurt_bot_falls_back_out_of_sight() {
    let nav = shared::nav::nav();
    let eye = Vec3::Y * 1.6;
    let clear = |a: Vec3, b: Vec3| level_hit(a + eye, b + eye, &NO_RUBBLE).is_none();
    // Some places about the middle point in plain view of someone 15-25 m off, with somewhere to
    // hide close by.
    let near: Vec<Vec3> = nav.nodes_near(points()[2].pos, 25.0).into_iter().map(|i| nav.nodes[i as usize]).filter(|n| !n.water && n.on_ground()).map(|n| n.pos).collect();
    let mut stages = Vec::new();
    for a in near.iter().step_by(97) {
        let b = near.iter().step_by(13).find(|b| {
            (15.0..25.0).contains(&a.distance(**b))
                && clear(*a, **b)
                && near.iter().any(|h| h.distance(*a) < 8.0 && h.distance(**b) > a.distance(**b) && !clear(**b, *h))
        });
        stages.extend(b.map(|b| (*a, *b)));
    }
    stages.truncate(8);
    assert!(stages.len() >= 5, "{}", stages.len());
    let mut fell_back = 0;
    for (i, &(a, b)) in stages.iter().enumerate() {
        let (mut sim, bot) = nth_bot(a, Class::Medic, 2 * i);
        let team = sim.team(bot).other();
        let enemy = sim.spawn_player_on(team, b);
        // Point it at them to start with (a hit from there), badly hurt.
        sim.world().get_mut::<Health>(bot).unwrap().hp = 30;
        sim.world().resource_mut::<game_server::bots::Hits>().0.push(game_server::bots::Hit { victim: bot, attacker: enemy, from: b + eye });
        let mut hid = false;
        for _ in 0..64 * 5 {
            sim.step(1);
            sim.teleport(enemy, b);
            sim.world().get_mut::<Health>(enemy).unwrap().hp = 100;
            // (The one in four who fight on still duck away to reload.)
            hid |= ["retreat", "reload"].contains(&mood(&mut sim, bot)) && !clear(b, sim.pos(bot));
        }
        // (A medic patches itself up there.)
        fell_back += usize::from(hid && sim.health(bot).hp > 30);
    }
    // (Not all: some have nowhere near enough by foot.)
    assert!(fell_back * 2 > stages.len(), "fell back {fell_back} times of {}", stages.len());
}

/// However many bots are after one person, only a couple shoot straight at them; when one of those
/// is gone, another takes over. Bots don't get that courtesy.
#[test]
fn only_a_couple_of_bots_shoot_straight_at_a_person() {
    let mut sim = Sim::with_bots(BotSettings { count: 0, shoot: true, ..default() });
    let range = shared::map::test_range();
    // The person joins first, on Cobalt; ten bots fill up the teams, and Cobalt's are dropped.
    let person = sim.spawn_player_on(shared::conquest::Team::Cobalt, range);
    let bots: Vec<Entity> = (0..10).map(|i| spawn_bot(sim.world(), Some(range + Vec3::new(i as f32 * 2.0 - 9.0, 0.0, 20.0)))).collect();
    let (mates, bots): (Vec<Entity>, Vec<Entity>) = bots.into_iter().partition(|b| sim.team(*b) == shared::conquest::Team::Cobalt);
    for m in mates {
        sim.world().despawn(m);
    }
    assert!(bots.len() >= 4);
    let counts = |sim: &mut Sim| {
        let world: &World = sim.world();
        let on: Vec<bool> = bots.iter().filter_map(|b| world.get::<Bot>(*b)).filter(|b| b.fighting()).map(|b| b.shooting_wide()).collect();
        (on.iter().filter(|w| !**w).count(), on.len())
    };
    let (mut most, mut before) = (0, 0);
    for _ in 0..64 * 4 {
        sim.world().get_mut::<Health>(person).unwrap().hp = 100;
        sim.teleport(person, range);
        sim.step(1);
        let (straight, all) = counts(&mut sim);
        // (Shared out at the start of each tick: one that's only just seen them hasn't a turn yet.)
        if all == before {
            assert_eq!(straight, all.min(MAX_ON_HUMAN), "of {all}");
        }
        before = all;
        most = most.max(all);
    }
    assert!(most > MAX_ON_HUMAN, "enough of them were after the person: {most}");
}

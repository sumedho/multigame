//! Simulation tests on Narrows (one process per file: the map is chosen once per process).

use bevy::prelude::*;
use game_server::sim::Sim;
use shared::conquest::Team;

/// A bot in the river under Narrows' west bridge, with the north half of the deck's west end
/// blown away (as it often is in a match), heading for C across the river. Its banks are barely
/// above the water, so there's no room to swim under what's left of the deck: bots were sent
/// that way anyway (the nav grid checked for room above the river bed, not where a swimmer
/// floats) and bobbed against the deck's edge for minutes.
#[test]
fn bots_dont_get_stuck_swimming_under_a_bridge() {
    shared::map::select("narrows").unwrap();
    let mut sim = Sim::with_bots(game_server::bots::BotSettings { count: 2, ..default() });
    sim.set_point('B', Some(Team::Cobalt));
    sim.set_point('C', Some(Team::Ember));
    sim.set_point('D', Some(Team::Ember));
    sim.step_secs(1.0);
    let bot = {
        let w = sim.world();
        let mut q = w.query_filtered::<(Entity, &Team), With<game_server::bots::Bot>>();
        q.iter(w).find(|(_, t)| **t == Team::Cobalt).unwrap().0
    };
    {
        let w = sim.world();
        let mut q = w.query::<&mut shared::level::Rubble>();
        let mut rubble = q.single_mut(w).unwrap();
        for (i, b) in shared::level::blocks().iter().enumerate() {
            let c = (b.aabb().min + b.aabb().max) / 2.0;
            if c.x > -58.0 && c.x < -48.8 && c.z > 3.5 && c.z < 10.0 && c.y > 5.0 {
                rubble.destroy(i);
            }
        }
    }
    sim.step(2);
    // In the water, in the corner of the hole.
    let x = -49.2;
    let surface = shared::terrain::water_level(x, 3.9).expect("the river");
    sim.teleport(bot, Vec3::new(x, surface - shared::movement::FLOAT_DEPTH, 3.9));

    // Never in one place (within a metre) for more than 4 s.
    let mut trail: Vec<Vec3> = Vec::new();
    for _ in 0..20 * 4 {
        sim.step(16);
        trail.push(sim.pos(bot));
        if trail.len() > 16 {
            trail.remove(0);
            let first = trail[0];
            assert!(trail.iter().any(|p| (p.xz() - first.xz()).length() > 1.0), "stuck at {first} for 4 s");
        }
    }
}

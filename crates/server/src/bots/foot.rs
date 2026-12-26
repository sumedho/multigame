//! Bots on foot: getting there, fighting, and using their gadgets.

use super::*;

/// Is an enemy (on foot or in a vehicle) right by one of `me`'s charges, with `me` well away?
pub(super) fn should_detonate(me: Entity, pos: Vec3, team: Team, world: &Situation) -> bool {
    world.charges.iter().filter(|(owner, _)| *owner == me).any(|(_, at)| {
        let clear = at.distance(pos) > 8.0;
        let infantry = world.players.iter().any(|p| p.alive && p.team != team && p.body.distance(*at) < 3.0);
        let vehicle = world.vehicles.iter().any(|v| v.crew.is_some_and(|t| t != team) && v.pos.distance(*at) < v.kind.half().max_element() + 1.5);
        clear && (infantry || vehicle)
    })
}

/// How far off a bot on foot notices people, by its class's main weapon: a marksman watches the
/// distance, a medic with a carbine doesn't pick fights it can't win. (It was 45 m for everyone,
/// so every fight was at 10-40 m whatever the ground, and bot matches said nothing about a map's
/// long sightlines.)
pub fn sight_range(kind: shared::weapon::WeaponKind) -> f32 {
    use shared::weapon::WeaponKind as W;
    match kind {
        W::Marksman => 120.0,
        W::Rifle => 80.0,
        W::Carbine => 60.0,
        _ => 45.0,
    }
}

/// The range a weapon is best at, for picking where to fight from.
pub(super) fn ideal_range(kind: shared::weapon::WeaponKind) -> f32 {
    use shared::weapon::WeaponKind as W;
    match kind {
        W::Smg => 12.0,
        W::Marksman => 45.0,
        W::GrenadeLauncher | W::Launcher => 35.0,
        _ => 22.0,
    }
}

/// A bot on foot, as `on_foot` and its parts need it.
#[derive(Clone, Copy)]
pub(super) struct Soldier<'a> {
    pub(super) me: Entity,
    pub(super) pos: Vec3,
    pub(super) eye: Vec3,
    pub(super) health: &'a Health,
    pub(super) weapon: &'a Weapon,
    pub(super) loadout: &'a Loadout,
    pub(super) team: Team,
    pub(super) class: Class,
    pub(super) gadget: &'a Gadget,
    pub(super) settings: &'a BotSettings,
    pub(super) world: &'a Situation<'a>,
}

/// The next stretch of the way to its goal.
struct Way {
    /// The next place to head for, and whether to jump to get there.
    next: Vec3,
    jump: bool,
    /// No weaving where it'd take you off a ledge or into the water.
    careful: bool,
    /// Already there.
    in_goal: bool,
    /// The defensive post it's on its way to (or at).
    post: Option<Vec3>,
    dest: Dest,
}

pub(super) fn on_foot(bot: &mut Bot, who: &Soldier, goal: Goal) -> PlayerInput {
    let Soldier { pos, weapon, team, .. } = *who;
    let mut input = PlayerInput::default();
    if !who.health.is_alive() {
        return input;
    }

    // Unstick: if we haven't moved in half a second, sidestep and jump for a bit.
    if bot.ticks.is_multiple_of(32) {
        if pos.distance(bot.walk.last_pos) < 0.5 && bot.walk.recover == 0 {
            bot.walk.recover = 48;
        }
        bot.walk.last_pos = pos;
    }
    let recovering = bot.walk.recover > 0;
    bot.walk.recover = bot.walk.recover.saturating_sub(1);

    let enemy = pick_fight(bot, who);
    notice(bot, who, enemy.as_ref());
    if let Some(ride) = bot.ride
        && let Some(input) = walk_to_ride(bot, who, ride, enemy.is_some(), recovering)
    {
        return input;
    }

    if let Some(e) = &enemy {
        consider_retreat(bot, who, e);
    }
    if let Some(input) = fall_back(bot, who, enemy.as_ref()) {
        return input;
    }
    if enemy.is_none()
        && let Some(mut input) = hunt(bot, who, goal)
    {
        // (The gun, not the launcher it had out for a vehicle.)
        input.slot = pick_weapon(bot, who, None).0;
        bot.combat.steering_rocket = false;
        return input;
    }

    let way = find_way(bot, who, goal);
    let rocket_at;
    (input.slot, rocket_at) = pick_weapon(bot, who, enemy.as_ref());
    let Some(enemy) = enemy else {
        bot.combat.steering_rocket = false;
        bot.cover.spot = None;
        if let Goal::Beside(at) = goal {
            let mut beside = keep_beside(bot, who, at, way.next, way.jump, recovering);
            beside.slot = input.slot;
            let ammo = beside.gadget;
            use_gadget(bot, who, goal, &way, 1, recovering, &mut beside);
            beside.gadget |= ammo;
            return beside;
        }
        // At its post: stay put, watching the way the enemy will come.
        if let Some(post) = way.post
            && (post - pos).with_y(0.0).length() < 1.5
        {
            let enemy_home = points()[home_point(team.other())].pos;
            bot.aim = turn_towards(bot.aim, Look { yaw: look_at(pos, enemy_home).yaw, pitch: 0.0 }, TURN_WALK);
            input.look = bot.aim;
            input.reload = weapon.ammo < weapon.kind.spec().magazine;
            return input;
        }
        // Changes every second or two, for things it does now and then.
        let whim = hash(bot.ticks / 90 + bot.index * 7919);
        travel(bot, who, goal, &way, whim, &mut input);
        input.reload = weapon.ammo < weapon.kind.spec().magazine / 3;
        use_gadget(bot, who, goal, &way, whim, recovering, &mut input);
        if recovering {
            input.strafe = bot.hand;
            input.jump = true;
        }
        return input;
    };
    fight(bot, who, goal, &enemy, rocket_at, &way, &mut input);
    input
}

/// The enemy to fight, if any (and remember it).
fn pick_fight(bot: &mut Bot, who: &Soldier) -> Option<Sighting> {
    let Soldier { me, pos, eye, weapon, loadout, team, class, settings, world, .. } = *who;
    // In the water: forget the fight and get out.
    let swimming = shared::terrain::is_swimming(pos);
    // Out of ammo: no point picking a fight (it's off to resupply).
    let enemy = if settings.shoot && !swimming && !weapon.is_dry() { spot_enemy(bot, me, team, eye, sight_range(class.weapon()), world) } else { None };
    // Engineers with rockets left go after enemy aircraft (heard from far off, wherever they're
    // looking), unless someone's right on top of them.
    let has_rockets = class == Class::Engineer && loadout.secondary(weapon).is_some_and(|l| !l.is_dry());
    let enemy = if settings.shoot && !swimming && has_rockets && enemy.as_ref().is_none_or(|e| e.dist > 15.0 && e.vehicle.is_none()) {
        spot_aircraft(me, team, eye, world).or(enemy)
    } else {
        enemy
    };
    track(bot, enemy.as_ref());
    enemy
}

/// On its way to a vehicle, to drive it (or, a gunship, to be its gunner): what to do to get there
/// and in. `None` to carry on with its goal: it's fighting, or the vehicle's taken or too far.
fn walk_to_ride(bot: &mut Bot, who: &Soldier, ride: Entity, fighting: bool, recovering: bool) -> Option<PlayerInput> {
    let Soldier { pos, eye, team, world, .. } = *who;
    let mut input = PlayerInput::default();
    // (To drive it; or, a gunship still on the ground, to be its gunner.)
    let wanted = |v: &VehicleInfo| {
        if bot.gunner_ride {
            (v.gunner_wanted || (bot.following.is_some() && v.free_seats > 0)) && v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT
        } else {
            !v.driver
        }
    };
    match world.vehicles.iter().find(|v| v.entity == ride && wanted(v) && v.crew.is_none_or(|t| t == team)) {
        Some(v) if !fighting => {
            let reach = ENTER_RANGE + v.kind.half().x.max(v.kind.half().z) * 0.6 - 0.6;
            let to = (v.pos - pos).with_y(0.0);
            if to.length() < reach {
                if bot.interact_wait == 0 {
                    input.interact = true;
                    bot.interact_wait = 64;
                }
                bot.aim = turn_towards(bot.aim, look_at(eye, v.pos.with_y(eye.y)), TURN_WALK);
            } else if to.length() > 60.0 {
                // Wandered off (or never parked near): not worth the walk.
                bot.ride = None;
            } else {
                // The way there, not a straight line (one left across the river had bots
                // hopping against a bridge's railing).
                let (next, jump) = next_step(bot, pos, Dest::Spot(v.pos), world);
                input.forward = 1;
                input.sprint = to.length() > 8.0;
                input.jump = jump;
                bot.aim = turn_towards(bot.aim, look_at(eye, next.with_y(eye.y)), TURN_WALK);
                if recovering {
                    input.strafe = bot.hand;
                    input.jump = true;
                }
            }
            if bot.ride.is_some() {
                input.look = bot.aim;
                return Some(input);
            }
        }
        Some(_) => {}
        None => {
            bot.ride = None;
            bot.gunner_ride = false;
        }
    }
    None
}

/// Where to go next to get to `goal`.
fn find_way(bot: &mut Bot, who: &Soldier, goal: Goal) -> Way {
    let Soldier { pos, team, world, .. } = *who;
    let skill = bot.skills();
    // Where to: a control point (flankers by the covered way, out of its defenders' sight), a
    // defensive post by a quiet point we hold (half the defenders), or a spot on an errand.
    let point = goal.point();
    let post = point
        .filter(|&i| skill.level >= 2 && bot.role == Role::Defend && bot.mate().is_multiple_of(2) && world.owner[i] == Some(team) && !world.attacked[i])
        .and_then(|i| {
            let posts = shared::nav::posts(i, team);
            (!posts.is_empty()).then(|| posts[(bot.mate() as usize / 2) % posts.len()])
        });
    let dest = match (post, point) {
        (Some(at), _) => Dest::Spot(at),
        (None, Some(i)) => Dest::Point(i, skill.level >= 3 && bot.role == Role::Flank),
        (None, None) => Dest::Spot(goal.pos()),
    };
    let (next, nav_jump) = next_step(bot, pos, dest, world);
    // (No weaving where it'd take you off a ledge or into the water.)
    let careful = nav_jump || shared::terrain::water_level(pos.x, pos.z).is_some() || (next.y - pos.y).abs() > 0.3;
    Way { next, jump: nav_jump, careful, in_goal: goal.reached(pos), post, dest }
}

/// Which weapon to have out (as `PlayerInput::slot`), and the vehicle to send a rocket at, if any.
fn pick_weapon(bot: &Bot, who: &Soldier, enemy: Option<&Sighting>) -> (u8, Option<Vec3>) {
    let Soldier { weapon, loadout, class, world, .. } = *who;
    let skill = bot.skills();
    // Engineers take on vehicles with the launcher (while it has rockets), everything else with
    // the carbine.
    let rocket_at = enemy
        .and_then(|e| e.vehicle)
        .and_then(|v| world.vehicles.iter().find(|i| i.entity == v))
        .filter(|_| loadout.secondary(weapon).is_some_and(|l| !l.is_dry()))
        .map(|v| v.pos);
    // Recon: the SMG for anyone close, the marksman rifle further out (switching takes a moment, so
    // with a gap between the two).
    let smg = class == Class::Recon && loadout.secondary(weapon).is_some_and(|l| !l.is_dry());
    let close = enemy.map(|e| e.dist);
    let smg_range = close.is_some_and(|d| d < 20.0 || (d < 26.0 && loadout.secondary_active));
    // Assault: the grenade launcher at mid range, now and then (it has grenades). Not too often:
    // the rifle's the better bet for a bot.
    let lobbing = class == Class::Assault
        && skill.level >= 3
        && loadout.secondary(weapon).is_some_and(|l| !l.is_dry())
        && close.is_some_and(|d| (20.0..70.0).contains(&d))
        && (bot.ticks / 192 + bot.mate()).is_multiple_of(3);
    let slot = if rocket_at.is_some() || (smg && smg_range) || lobbing { 2 } else { 1 };
    (slot, rocket_at)
}

/// Fight: aim (turning at a human-ish rate), keep moving, fire once it's had time to react.
fn fight(bot: &mut Bot, who: &Soldier, goal: Goal, enemy: &Sighting, rocket_at: Option<Vec3>, way: &Way, input: &mut PlayerInput) {
    let Soldier { pos, eye, health, weapon, class, gadget, world, .. } = *who;
    let skill = bot.skills();
    let shot = weapon.kind.spec().shot;
    let w = wobble(bot, 0.03 * skill.wobble);
    // A rocket is steered onto the vehicle itself, so aim at its middle (no lead needed).
    let aim_point = match rocket_at {
        Some(at) if weapon.kind == shared::weapon::WeaponKind::Launcher => at,
        _ => lead(eye, enemy.at, enemy.vel * skill.lead, shot),
    };
    let wanted = if weapon.kind == shared::weapon::WeaponKind::GrenadeLauncher {
        lob(eye, enemy.at, enemy.vel * skill.lead)
    } else {
        look_at(eye, aim_point)
    };
    // Human mistakes: the first shots after it reacts go a little wide (closing in over half a
    // second), and being hit throws its aim off for a moment.
    let settling = bot.combat.seen.saturating_sub(bot.reaction_ticks()) < 32;
    let opening = if settling {
        let k = 1.0 - bot.combat.seen.saturating_sub(bot.reaction_ticks()) as f32 / 32.0;
        0.05 * k * skill.wobble * if bot.mate().is_multiple_of(2) { 1.0 } else { -1.0 } * f32::from(bot.hand)
    } else {
        0.0
    };
    let flinch = if bot.combat.flinch > 0 { 0.05 * skill.wobble * (bot.ticks as f32 * 1.7).sin() } else { 0.0 };
    let wanted = Look { yaw: wanted.yaw + w.yaw + opening + flinch, pitch: wanted.pitch + w.pitch + flinch * 0.6 };
    bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * skill.turn);
    input.look = bot.aim;
    // Somewhere to fight from: cover that still sees them (looked for every second or so).
    bot.cover.wait = bot.cover.wait.saturating_sub(1);
    if skill.level >= 2 && bot.cover.wait == 0 && bot.cover.spot.is_none() && (bot.ticks + bot.index).is_multiple_of(64) {
        bot.cover.spot = pick_cover(pos, enemy.at + Vec3::Y * 0.5, ideal_range(weapon.kind));
        bot.cover.held = 0;
    }
    if bot.cover.spot.is_some_and(|s| (s - pos).xz().length() <= 0.7) {
        bot.cover.held += 1;
        if bot.cover.held > 192 {
            bot.cover.spot = None;
            bot.cover.wait = 160;
        }
    }
    let for_health = health.hp < 45 && matches!(goal, Goal::Errand(_)) && enemy.dist > 9.0;
    // The person it's with is moving on.
    let left_behind = bot.squad.lead.is_some_and(|(at, moving)| moving && at.distance(pos) > 16.0) && matches!(goal, Goal::Beside(_)) && enemy.dist > 9.0;
    if (bot.role == Role::Flank || for_health || left_behind) && !way.in_goal {
        // Flankers don't stop to trade shots: keep heading for the objective, firing on the move.
        // Nor does anyone on their way to a health pack, or keeping up with someone.
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, way.next);
    } else if let Some(spot) = bot.cover.spot.filter(|s| (*s - pos).xz().length() > 0.7) {
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, spot);
    } else if bot.cover.spot.is_some() {
        // In cover: hold still and shoot over it.
        (input.forward, input.strafe) = (0, 0);
    } else {
        let period = 40 + bot.mate() % 20;
        input.strafe = if (bot.ticks / period).is_multiple_of(2) { bot.hand } else { -bot.hand };
        // Close to the weapon's range (a marksman hangs back).
        input.forward = if enemy.dist > (ideal_range(weapon.kind) * 1.3).max(28.0) { 1 } else if enemy.dist < 9.0 { -1 } else { 0 };
    }
    // Don't back or sidestep into deep water mid-fight.
    let step = Quat::from_rotation_y(bot.aim.yaw) * Vec3::new(input.strafe as f32, 0.0, -(input.forward as f32));
    if step != Vec3::ZERO && !nav_walkable(pos.x + step.x * 3.0, pos.z + step.z * 3.0, world.rubble) {
        input.strafe = -input.strafe;
        input.forward = 0;
    }
    let ready = bot.combat.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06;
    // Lob a grenade at someone at mid range now and then.
    let throw = class == Class::Assault
        && skill.level >= 2
        && ready
        && gadget.charges > 0
        && bot.gadget_wait == 0
        && (12.0..26.0).contains(&enemy.dist)
        && hash(bot.ticks / 64 + bot.index).is_multiple_of(4);
    if throw {
        input.look.pitch += 0.12 + enemy.dist * 0.008;
        input.gadget = true;
        bot.gadget_wait = 400;
    } else if weapon.kind == shared::weapon::WeaponKind::Launcher {
        let aircraft = enemy
            .vehicle
            .and_then(|v| world.vehicles.iter().find(|i| i.entity == v))
            .is_some_and(|v| shared::lockon::lockable(v.kind, v.pos));
        if aircraft {
            // Hold it on the aircraft until the lock's full, then fire a homing missile.
            input.fire = ready && bot.combat.locked;
            bot.combat.steering_rocket = false;
        } else {
            // Hold the trigger, steering the rocket all the way in.
            input.fire = ready || bot.combat.steering_rocket;
            bot.combat.steering_rocket = input.fire;
        }
        input.reload = weapon.ammo == 0;
    } else if weapon.kind == shared::weapon::WeaponKind::GrenadeLauncher {
        input.fire = ready;
        input.reload = weapon.ammo == 0;
    } else {
        // Fire in bursts.
        input.fire = ready && !(bot.ticks / 24).is_multiple_of(4);
        input.reload = weapon.ammo == 0;
    }
}

/// Move: towards the objective (round enemy points on the way), milling about inside its zone once
/// there. Not getting any further along its route (walking into something the route doesn't know
/// about, say)? Head off at an angle for a bit, alternating sides each time, to get round it.
fn travel(bot: &mut Bot, who: &Soldier, goal: Goal, way: &Way, whim: u32, input: &mut PlayerInput) {
    let Soldier { pos, world, .. } = *who;
    let to_goal = (goal.pos() - pos).with_y(0.0).length();
    if bot.ticks.is_multiple_of(64) {
        // (How far it has left to go along its route: the next place on it is always just ahead.)
        let left = distance_left(bot, pos, way.dest, world);
        let to = way.dest.pos();
        // (Further back than it could have run: it's been put there.)
        let moved = left > bot.walk.last_dist + 10.0;
        if way.in_goal || moved || left < bot.walk.best_dist - 2.0 || bot.walk.towards.distance(to) > 2.0 {
            bot.walk.best_dist = left;
            bot.walk.blocked = 0;
            bot.walk.last_dist = f32::MAX;
        }
        if !way.in_goal && bot.walk.detour == 0 && bot.walk.last_dist < f32::MAX && left > bot.walk.last_dist - 2.0 {
            bot.walk.detour = 80;
            bot.walk.detours += 1;
            bot.walk.blocked += 1;
        }
        bot.walk.last_dist = left;
        bot.walk.towards = to;
    }
    let detour = if bot.walk.detour > 0 && !way.careful {
        bot.walk.detour -= 1;
        let side = f32::from(if bot.walk.detours.is_multiple_of(2) { bot.hand } else { -bot.hand });
        // Boxed in (detours aren't getting it any closer): back out the way it came, then off to
        // the side, to get round whatever it's in.
        let angle = if bot.walk.blocked >= 3 { if bot.walk.detour > 40 { 2.9 } else { 1.5 } } else { 1.3 };
        side * angle
    } else {
        0.0
    };
    let wanted_yaw = if way.in_goal {
        if bot.ticks.is_multiple_of(90) {
            bot.walk.wander_yaw = (whim % 628) as f32 / 100.0;
        }
        let back_in = to_goal > goal.radius() * 0.6;
        if back_in { look_at(pos, goal.pos()).yaw } else { bot.walk.wander_yaw }
    } else {
        look_at(pos, way.next).yaw + detour
    };
    // A look towards gunfire, still heading where it was going (not on stairs or by the water).
    let footing = !way.careful || (!way.jump && (way.next.y - pos.y).abs() < 0.8 && shared::terrain::water_level(pos.x, pos.z).is_none());
    if let Some(at) = glancing_at(bot).filter(|_| detour == 0.0 && footing && bot.walk.recover == 0) {
        bot.aim = turn_towards(bot.aim, Look { yaw: look_at(pos, at).yaw, pitch: 0.0 }, TURN_FIGHT);
        input.look = bot.aim;
        let to = if way.in_goal { goal.pos() } else { way.next };
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, to);
        return;
    }
    let pace = if way.in_goal || detour != 0.0 { Pace::Run } else { pace(bot, who, goal) };
    if let Pace::Wait = pace {
        // Watching where they're off to.
        bot.aim = turn_towards(bot.aim, Look { yaw: look_at(pos, goal.pos()).yaw, pitch: 0.0 }, TURN_WALK);
        input.look = bot.aim;
        (bot.walk.recover, bot.walk.last_dist) = (0, f32::MAX);
        return;
    }
    bot.aim = turn_towards(bot.aim, Look { yaw: wanted_yaw, pitch: 0.0 }, TURN_WALK);
    input.look = bot.aim;
    input.forward = 1;
    if !way.in_goal {
        input.sprint = matches!(pace, Pace::Run);
        // Weave a little, so they're not trivially easy to hit (not while detouring).
        if detour == 0.0 && !way.careful {
            input.strafe = if (bot.ticks / 40 + bot.mate()).is_multiple_of(2) { bot.hand } else { -bot.hand };
            // (Not on top of each other.)
            input.strafe = elbow_room(bot, who, bot.aim.yaw).unwrap_or(input.strafe);
        }
        input.jump = (whim.is_multiple_of(7) && bot.ticks % 90 < 10 && !way.careful) || way.jump;
    }
}

/// Class gadgets, when nothing's shooting at us.
fn use_gadget(bot: &mut Bot, who: &Soldier, goal: Goal, way: &Way, whim: u32, recovering: bool, input: &mut PlayerInput) {
    let Soldier { me, pos, health, team, class, gadget, world, .. } = *who;
    let hurt_friend = world
        .players
        .iter()
        .any(|p| p.entity != me && p.alive && p.team == team && p.hp < 70 && p.body.distance(pos + Vec3::Y) < SUPPORT_RANGE);
    match class {
        Class::Medic if health.hp < 75 || hurt_friend => input.gadget = true,
        Class::Engineer => {
            let damaged = world.vehicles.iter().find(|v| {
                v.hull < v.kind.max_health() && v.crew.is_none_or(|t| t == team) && (v.pos - pos).with_y(0.0).length() < 4.5
            });
            if damaged.is_some() {
                input.gadget = true;
                input.forward = 0;
                input.strafe = 0;
            } else if gadget.charges > 0 && bot.gadget_wait == 0 && !way.in_goal {
                // Charges on the way in, where enemy vehicles will come (set off by `should_detonate`).
                let to_goal = (goal.pos() - pos).with_y(0.0).length();
                if (25.0..60.0).contains(&to_goal) && whim.is_multiple_of(5) {
                    input.gadget = true;
                    bot.gadget_wait = 900;
                }
            }
        }
        Class::Recon if recovering => input.gadget = true,
        _ => {}
    }
}

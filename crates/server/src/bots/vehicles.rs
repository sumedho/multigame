//! Bots in vehicles: driving, flying, and working the guns.

use super::*;

/// Gunship cruising height above the ground.
pub(super) const GUNSHIP_ALTITUDE: f32 = 26.0;
/// A gunship lower than this (its centre, over the ground) is on the ground: it can be boarded.
pub(super) const GUNSHIP_BOARD_HEIGHT: f32 = 3.0;
/// How long (ticks) a bot pilot waits on the ground for a gunner who's on the way.
pub(super) const GUNNER_WAIT_TICKS: u32 = 64 * 8;
/// How long (ticks) a buggy's gunner stays by a point with nobody driving and nothing to shoot at.
pub(super) const COVER_TICKS: u32 = 64 * 15;
/// How far a bot gunner sends missiles at vehicles, and at people on foot.
pub(super) const MISSILE_RANGE: f32 = 170.0;
pub(super) const MISSILE_RANGE_INFANTRY: f32 = 110.0;

/// How many seconds until a Wasp flying as it is hits something (blocks or ground) along its path
/// over the next second, if it will. Checked from its belly and its middle, since it skims at
/// railing height.
pub(super) fn wasp_obstacle_in(v: &VehicleInfo, rubble: &Rubble) -> Option<f32> {
    const AHEAD_SECS: f32 = 1.0;
    let travel = v.vel * AHEAD_SECS;
    if travel.length() < 3.0 {
        return None;
    }
    [-0.6, 0.0]
        .into_iter()
        .filter_map(|dy| {
            let from = v.pos + Vec3::Y * dy;
            shared::weapon::level_hit(from, from + travel, rubble)
        })
        .fold(None, |best: Option<f32>, t| Some(best.map_or(t, |b| b.min(t))))
        .map(|t| t * AHEAD_SECS)
}

/// Where the segment `a -> b` first hits a block (not the ground: hover vehicles ride over hills),
/// as a fraction of the way along it.
pub(super) fn block_hit(a: Vec3, b: Vec3, rubble: &Rubble) -> Option<f32> {
    shared::movement::solid_blocks(rubble).filter_map(|bl| bl.aabb().segment_hit(a, b)).fold(None, |best: Option<f32>, t| Some(best.map_or(t, |x| x.min(t))))
}

/// The heading for a vehicle to steer to get to `target`: straight there if the way ahead is clear
/// of blocks for `ahead` metres (checked down its middle and both sides, at `heights` above its
/// centre), otherwise the nearest heading either side that is (trying its `side` first).
pub(super) fn steer_clear(v: &VehicleInfo, target: Vec3, ahead: f32, heights: &[f32], side: f32, rubble: &Rubble) -> f32 {
    let want = look_at(v.pos, target).yaw;
    let reach = (target - v.pos).with_y(0.0).length().min(ahead);
    let half = v.kind.half().x;
    let clear = |yaw: f32| {
        let dir = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        let right = Vec3::new(-dir.z, 0.0, dir.x);
        heights.iter().all(|h| {
            [-half, 0.0, half].iter().all(|o| {
                let from = v.pos + Vec3::Y * *h + right * *o;
                block_hit(from, from + dir * reach, rubble).is_none()
            })
        })
    };
    for k in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, -4.0] {
        let yaw = want + k * side * 0.35;
        if clear(yaw) {
            return yaw;
        }
    }
    want
}

/// How a drive is going.
struct Leg {
    goal: Goal,
    /// How far (across) there is to go.
    dist: f32,
    arrived: bool,
    /// It's been a while since it got any nearer.
    no_progress: bool,
}

/// Driving (or flying) a vehicle towards the objective, shooting with its gun if it has one.
pub(super) fn drive(
    bot: &mut Bot,
    me: Entity,
    team: Team,
    v: &VehicleInfo,
    goal: Goal,
    settings: &BotSettings,
    world: &Situation,
) -> PlayerInput {
    let mut input = PlayerInput::default();
    let spec = v.kind.spec();
    bot.ride = None;
    // A missile closing in: flares. (Not every pilot reacts in time: some lives, never.)
    if v.kind.is_aircraft() {
        let incoming = world.missiles.iter().any(|(at, t)| *t == v.entity && at.distance(v.pos) < 90.0);
        input.flares = incoming && !hash(bot.index * 31 + bot.lives).is_multiple_of(4);
    }
    // Bail out of a wreck, or out of a buggy at the objective (to capture on foot).
    let flat_to_goal = (goal.pos() - v.pos).with_y(0.0);
    let point = goal.point();
    // There: in the zone, or on the open ground round it, as near as it can drive (driving on
    // into a walled compound, or up a steep bank, gets it wedged). A buggy drops its driver off
    // there (its gunner stays, to cover them: see `man_gun`); a tank parks there once it's run into something, and covers the point.
    let near_point = flat_to_goal.length() < goal.radius() + 25.0
        && point.is_some_and(|i| shared::nav::vehicle_nav().at_point(i, v.pos));
    let arrived = flat_to_goal.length() < goal.radius() + 2.0
        || (near_point && (v.kind == Vehicle::Buggy || (v.kind == Vehicle::Tank && bot.driving.stalls > 0)));
    let no_progress = !progress(bot, goal, flat_to_goal.length(), arrived);
    // (A tank's worth sticking with: it takes more getting stuck to give up on one.)
    let give_up = if v.kind == Vehicle::Tank { 6 } else { 3 };
    let leave = v.hull < spec.max_health / 4 || (v.kind == Vehicle::Buggy && arrived) || bot.driving.stalls >= give_up;
    let side = f32::from(if bot.mate().is_multiple_of(2) { bot.hand } else { -bot.hand });
    // Every eighth of a second: the way to the objective (the vehicle flow field, round
    // buildings and walls), and a heading that's clear of anything right in front.
    if bot.ticks.is_multiple_of(8) {
        let route = point
            .and_then(|i| shared::nav::vehicle_nav().towards(i, v.pos))
            .filter(|_| flat_to_goal.length() > goal.radius() + 20.0)
            .unwrap_or(goal.pos());
        bot.driving.steer_yaw = match v.kind {
            Vehicle::Buggy | Vehicle::Tank => steer_clear(v, route, 18.0, &[0.0], side, world.rubble),
            Vehicle::Bike => steer_clear(v, route, (v.vel.length() * 1.2).max(12.0), &[-0.6, 0.0], side, world.rubble),
            Vehicle::Gunship => look_at(v.pos, goal.pos()).yaw,
        };
    }
    if leave {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }

    // The gun: from its pivot, at enemies in view.
    let gun = spec.gun;
    let pivot = gun.map_or(v.pos + Vec3::Y * 2.0, |g| v.pos + v.rot * g.pivot);
    let range = match v.kind {
        Vehicle::Gunship => 100.0,
        _ => 80.0,
    };
    let enemy = match gun {
        Some(_) if settings.shoot => spot_enemy(bot, me, team, pivot, range, world),
        _ => None,
    };
    track(bot, enemy.as_ref());
    // Tanks: the machine gun for people on foot, the cannon for vehicles (and anyone far off).
    if spec.coax.is_some() {
        let infantry = enemy.as_ref().is_some_and(|e| e.vehicle.is_none() && e.dist < 60.0);
        input.slot = if infantry { 2 } else { 1 };
    }
    let gun = if input.slot == 2 { spec.coax } else { gun };
    if let (Some(enemy), Some(g)) = (&enemy, gun) {
        let w = wobble(bot, 0.04 * bot.skills().wobble);
        let wanted = look_at(pivot, lead(pivot, enemy.at, enemy.vel * bot.skills().lead, g.shot));
        let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
        // Bursts, and only when close enough to have a chance.
        // (And only once the gun itself has come round: a turret trails the view, and the Wasp's
        // gun points where its nose does.)
        let pointing = if g.fixed {
            shared::vehicle::within_cone(v.rot * Vec3::NEG_Z, look_direction(&wanted), g.gimbal)
        } else {
            look_direction(&shared::vehicle::turret_look(&v.gun))
        };
        input.fire = bot.combat.seen > bot.reaction_ticks()
            && aim_error(bot.aim, wanted) < 0.05
            && pointing.angle_between(look_direction(&wanted)) < 0.07
            && enemy.dist < 80.0
            && !(bot.ticks / 40).is_multiple_of(3)
            // Let an overheating gun cool off a bit rather than lock up.
            && v.gun.heat < shared::vehicle::HEAT_MAX * 3 / 4;
    }

    let leg = Leg { goal, dist: flat_to_goal.length(), arrived, no_progress };
    match v.kind {
        Vehicle::Bike => ride_bike(bot, v, &leg, enemy.as_ref(), world, &mut input),
        // A gunner's on the way: give them a moment to climb in.
        Vehicle::Gunship | Vehicle::Buggy
            if v.gunner_wanted && world.gunner_claims.contains(&v.entity) && bot.driving.ticks < GUNNER_WAIT_TICKS && enemy.is_none() => {}
        Vehicle::Gunship => fly_gunship(bot, v, &leg, enemy.as_ref(), &mut input),
        Vehicle::Buggy | Vehicle::Tank => steer_hull(bot, v, &leg, enemy.as_ref(), &mut input),
    }
    input.look = bot.aim;
    input
}

/// Getting anywhere? Not 3 m nearer in 4 s (and not there, nor stopped to fight) is a stall.
fn progress(bot: &mut Bot, goal: Goal, dist: f32, arrived: bool) -> bool {
    if bot.driving.goal != goal.pos() || dist < bot.driving.best - 3.0 {
        // A new objective: a fresh start at getting there.
        if bot.driving.goal != goal.pos() {
            bot.driving.stalls = 0;
        }
        bot.driving.goal = goal.pos();
        bot.driving.best = dist;
        bot.driving.since = 0;
    } else {
        bot.driving.since += 1;
    }
    let no_progress = !arrived && bot.driving.since > 256;
    if no_progress {
        bot.driving.since = 0;
        bot.driving.best = dist;
    }
    !no_progress
}

/// A Wasp: low and fast to the objective (boosting on the long straights), then hover there to
/// capture it from the saddle. The gun is fixed, so fighting means pointing the bike at the enemy,
/// keeping moving.
fn ride_bike(bot: &mut Bot, v: &VehicleInfo, leg: &Leg, enemy: Option<&Sighting>, world: &Situation, input: &mut PlayerInput) {
    let speed = v.vel.with_y(0.0).length();
    if enemy.is_some() {
        input.forward = 1;
        // A dodge now and then.
        input.strafe = if (bot.ticks / 50 + bot.mate()).is_multiple_of(5) { if bot.mate().is_multiple_of(2) { bot.hand } else { -bot.hand } } else { 0 };
    } else {
        let ground = shared::terrain::height_at(v.pos);
        // Keep low: nose down a touch when above skimming height, up a touch below it.
        let pitch = if v.pos.y > ground + 4.0 { -0.12 } else { 0.04 };
        let wanted = Look { yaw: bot.driving.steer_yaw, pitch };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
        let heading_error = wrap(wanted.yaw - yaw_of(v.rot)).abs();
        if leg.arrived {
            input.forward = if speed > 4.0 { -1 } else { 0 };
        } else {
            input.forward = 1;
            input.jump = leg.dist > 70.0 && heading_error < 0.25;
        }
        // Stuck against something: give up on the bike.
        bot.driving.stalled = if speed < 1.0 && !leg.arrived { bot.driving.stalled + 1 } else { 0 };
        if bot.driving.stalled > 120 {
            bot.driving.stalled = 0;
            bot.driving.stalls += 3;
        }
    }
    if leg.no_progress && enemy.is_none() {
        bot.driving.stalls += 3;
    }
    // Something in the way (a wall, a bridge's railing, rising ground) within about a
    // second: pull up over it, no boosting, and brake hard if it's too close to clear.
    // (It skims at the height of railings and low walls, and flies too fast to turn.)
    if let Some(secs) = wasp_obstacle_in(v, world.rubble) {
        bot.aim.pitch = bot.aim.pitch.max(0.55);
        input.jump = false;
        if secs < 0.3 {
            input.forward = -1;
        }
    }
}

/// A gunship: climb to cruising height, then circle the objective; face whoever we're shooting.
fn fly_gunship(bot: &mut Bot, v: &VehicleInfo, leg: &Leg, enemy: Option<&Sighting>, input: &mut PlayerInput) {
    let ground = shared::terrain::height_at(v.pos);
    let wanted_alt = ground.max(leg.goal.pos().y) + GUNSHIP_ALTITUDE;
    input.jump = v.pos.y < wanted_alt - 2.0;
    input.sprint = v.pos.y > wanted_alt + 4.0;
    let around = if leg.dist > 60.0 {
        leg.goal.pos()
    } else {
        let rel = v.pos - leg.goal.pos();
        let angle = rel.z.atan2(rel.x) + if bot.mate().is_multiple_of(2) { 0.6 } else { -0.6 } * f32::from(bot.hand);
        leg.goal.pos() + Vec3::new(angle.cos(), 0.0, angle.sin()) * 40.0
    };
    if let Some(enemy) = enemy {
        input.forward = if (enemy.at - v.pos).with_y(0.0).length() > 45.0 { 1 } else { 0 };
        input.strafe = bot.hand;
    } else {
        let wanted = Look { yaw: look_at(v.pos, around).yaw, pitch: -0.15 };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
        // Only climb straight up until clear of the ground.
        input.forward = if v.pos.y > ground + 8.0 { 1 } else { 0 };
    }
}

/// A buggy or tank: steer the hull towards the objective; stop there (or to shoot) with the tank.
fn steer_hull(bot: &mut Bot, v: &VehicleInfo, leg: &Leg, enemy: Option<&Sighting>, input: &mut PlayerInput) {
    let heading = yaw_of(v.rot);
    let err = wrap(bot.driving.steer_yaw - heading);
    let speed = v.vel.with_y(0.0).length();
    let hold = v.kind == Vehicle::Tank && (leg.arrived || enemy.is_some_and(|e| e.dist < 50.0));
    if bot.driving.reversing > 0 {
        bot.driving.reversing -= 1;
        input.forward = -1;
        input.strafe = if bot.mate().is_multiple_of(2) { bot.hand } else { -bot.hand };
    } else if !hold {
        input.strafe = if err > 0.12 {
            -1
        } else if err < -0.12 {
            1
        } else {
            0
        };
        input.forward = if err.abs() > 1.3 { 0 } else { 1 };
        input.sprint = err.abs() < 0.3 && leg.dist > 40.0;
        // Stuck against something: back up and try another angle.
        bot.driving.stalled = if speed < 1.0 { bot.driving.stalled + 1 } else { 0 };
        if bot.driving.stalled > 90 || (leg.no_progress && !hold) {
            bot.driving.stalled = 0;
            bot.driving.stalls += 1;
            bot.driving.reversing = 80;
        }
    }
    if enemy.is_none() {
        // Turret (if any) looks where we're going.
        let wanted = Look { yaw: look_at(v.pos, leg.goal.pos()).yaw, pitch: 0.0 };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
    }
}

/// In the gunship's front seat: send missiles at enemy vehicles (and, with plenty left, at people
/// on foot), one at a time, holding the trigger to steer each one in.
pub(super) fn man_missiles(bot: &mut Bot, me: Entity, team: Team, v: &VehicleInfo, settings: &BotSettings, world: &Situation) -> PlayerInput {
    let mut input = PlayerInput::default();
    bot.ride = None;
    bot.gunner_ride = false;
    let low = v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT;
    // Nobody flying it (and it's on the ground): get out.
    if !v.driver && low {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    let eye = shared::vehicle::weapons_eye(v.pos, v.rot);
    let clear = |at: Vec3| level_hit(eye, at, world.rubble).is_none();
    // A crewed ground vehicle first: that's what the missiles are for.
    let vehicle = world
        .vehicles
        .iter()
        .filter(|t| !t.kind.is_aircraft() && t.crew.is_some_and(|c| c != team))
        .filter(|t| t.pos.distance(eye) < MISSILE_RANGE && clear(t.pos + Vec3::Y * 0.5))
        .min_by(|a, b| a.pos.distance(eye).total_cmp(&b.pos.distance(eye)))
        .map(|t| (t.pos, t.pos.distance(eye)));
    let target = if !settings.shoot {
        None
    } else if vehicle.is_some() {
        bot.combat.seen += 1;
        vehicle
    } else {
        let enemy = spot_enemy(bot, me, team, eye, MISSILE_RANGE_INFANTRY, world).filter(|e| e.vehicle.is_none() && v.missiles > 2);
        track(bot, enemy.as_ref());
        // (At their feet: it's the blast that gets them.)
        enemy.map(|e| (e.at - Vec3::Y * 0.8, e.dist))
    };
    if let Some((at, dist)) = target {
        let wanted = look_at(eye, at);
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
        let on_target = aim_error(bot.aim, wanted) < 0.08;
        if bot.gunner.missile_hold == 0 && bot.gadget_wait == 0 && on_target && v.missiles > 0 && bot.combat.seen > bot.reaction_ticks() && !low {
            // Long enough for it to get there, and a little more.
            let speed = ShotKind::WingMissile.spec().speed;
            bot.gunner.missile_hold = ((dist / speed * 64.0) as u32 + 24).min(6 * 64);
        }
    } else if bot.gunner.missile_hold == 0 {
        // Nothing to shoot: look where we're going.
        let ahead = Look { yaw: yaw_of(v.rot), pitch: -0.2 };
        bot.aim = turn_towards(bot.aim, ahead, TURN_VEHICLE);
        bot.combat.seen = 0;
    }
    if bot.gunner.missile_hold > 0 {
        bot.gunner.missile_hold -= 1;
        input.fire = bot.gunner.missile_hold > 0;
        if bot.gunner.missile_hold == 0 {
            // A breath before the next one.
            bot.gadget_wait = 96;
        }
    }
    input.look = bot.aim;
    input
}

/// At a mounted gun (the buggy's): fire it at enemies in view, in bursts. Once the driver's got
/// out (at the objective), it stays on the gun while there's anyone to shoot at, then follows.
pub(super) fn man_gun(bot: &mut Bot, me: Entity, team: Team, v: &VehicleInfo, settings: &BotSettings, world: &Situation) -> PlayerInput {
    let mut input = PlayerInput::default();
    bot.ride = None;
    bot.gunner_ride = false;
    let Some(gun) = v.kind.spec().mount else {
        return input;
    };
    let pivot = v.pos + v.rot * gun.pivot_towards(v.rot.inverse() * shared::vehicle::gun_aim(&gun, &bot.aim));
    let enemy = if settings.shoot { spot_enemy(bot, me, team, pivot, 70.0, world) } else { None };
    track(bot, enemy.as_ref());
    bot.gunner.idle = if v.driver || enemy.is_some() { 0 } else { bot.gunner.idle + 1 };
    // The driver's got out: near a point, stay and cover it for a while; anywhere else, get out too.
    let by_point = points().iter().any(|p| p.home.is_none() && (p.pos - v.pos).with_y(0.0).length() < p.radius + 27.0);
    // (Or with someone: off after them.)
    let patience = if bot.squad.lead.is_some() { 32 } else if by_point { COVER_TICKS } else { 64 * 4 };
    if bot.gunner.idle > patience {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    match &enemy {
        Some(enemy) => {
            let w = wobble(bot, 0.04 * bot.skills().wobble);
            let wanted = look_at(pivot, lead(pivot, enemy.at, enemy.vel * bot.skills().lead, gun.shot));
            let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
            bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
            input.fire = bot.combat.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06 && !(bot.ticks / 40).is_multiple_of(3);
        }
        None => {
            // Nothing to shoot: watch the way we're going.
            bot.aim = turn_towards(bot.aim, Look { yaw: yaw_of(v.rot), pitch: 0.0 }, TURN_VEHICLE);
        }
    }
    input.look = bot.aim;
    input
}

/// In a passenger seat: shoot from it, and get out if nobody's driving.
pub(super) fn ride_along(
    bot: &mut Bot,
    me: Entity,
    team: Team,
    v: &VehicleInfo,
    weapon: &Weapon,
    settings: &BotSettings,
    world: &Situation,
) -> PlayerInput {
    let mut input = PlayerInput::default();
    if !v.driver {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    let eye = v.pos + Vec3::Y * 1.5;
    let enemy = if settings.shoot { spot_enemy(bot, me, team, eye, 45.0, world) } else { None };
    track(bot, enemy.as_ref());
    if let Some(enemy) = &enemy {
        let wanted = look_at(eye, lead(eye, enemy.at, enemy.vel * bot.skills().lead, weapon.kind.spec().shot));
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
        input.fire = bot.combat.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06;
        input.reload = weapon.ammo == 0;
    }
    input.look = bot.aim;
    input
}

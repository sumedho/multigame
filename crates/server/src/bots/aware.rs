//! What a bot on foot does about enemies it can't see (any more): it remembers where it last saw
//! someone, turns to whoever hits it, glances towards gunfire, and falls back out of sight when
//! it's losing. It only ever knows what a person would: a place, getting older, never where the
//! enemy has got to since.

use super::*;

/// How far off gunfire is heard.
const GUNFIRE_RANGE: f32 = 50.0;
/// How far a bot goes to look for someone it's lost.
const SEARCH_RANGE: f32 = 28.0;
/// Ticks it searches for before giving up.
const SEARCH_TICKS: u32 = 64 * 7;
/// Hurt enough to fall back.
const HURT: u16 = 35;
/// How many bots may shoot straight at one human on foot at a time (see `share_out_humans`).
pub const MAX_ON_HUMAN: usize = 2;

#[derive(Default)]
pub(super) struct Awareness {
    contact: Option<Contact>,
    /// Who hit it last, and ticks left of holding that against them.
    pub(super) attacker: Option<(Entity, u32)>,
    /// Gunfire it's looking towards: where, ticks before it reacts, ticks of looking left.
    glance: Option<(Vec3, u32, u32)>,
    glance_wait: u32,
    retreat: Option<Retreat>,
    /// Ticks until it may fall back again.
    retreat_wait: u32,
}

/// An enemy it knows of but can't see.
#[derive(Clone, Copy)]
struct Contact {
    who: Entity,
    /// Where it thinks they are (the middle of the body).
    at: Vec3,
    /// Where the bot last saw them from.
    seen_from: Vec3,
    /// Ticks since it lost sight of them, or was hit.
    age: u32,
    /// Ticks before it reacts (hit out of nowhere).
    delay: u32,
    /// It was hit from there, rather than having seen them.
    hit: bool,
    /// Ticks it's been looking about where they were.
    arrived: u32,
}

#[derive(Clone, Copy)]
struct Retreat {
    spot: Vec3,
    ticks: u32,
    /// Ticks it's been there.
    held: u32,
    /// Only to reload.
    reload: bool,
}

/// A player hit by another's bullet, for the bots to notice.
#[derive(Clone, Copy)]
pub struct Hit {
    pub victim: Entity,
    pub attacker: Entity,
    /// Where the attacker was (the middle of the body).
    pub from: Vec3,
}

/// Hits since the bots last thought (they take them all each tick).
#[derive(Resource, Default)]
pub struct Hits(pub Vec<Hit>);

impl Bot {
    /// What it's up to about an enemy it can't see (for the dev API and tests).
    pub fn mood(&self) -> &'static str {
        match (&self.aware.retreat, &self.aware.contact) {
            _ if self.fighting() && self.aware.retreat.is_none() => "fight",
            (Some(r), _) if r.reload => "reload",
            (Some(_), _) => "retreat",
            (None, Some(c)) if c.delay > 0 => "",
            (None, Some(c)) if c.age < self.hold_ticks() => "hold",
            (None, Some(_)) => "search",
            _ if self.squad.waiting => "regroup",
            _ => "",
        }
    }

    /// Shooting wide of a human, since enough others are shooting at them already.
    pub fn shooting_wide(&self) -> bool {
        self.combat.wide
    }

    /// How long it watches the place someone vanished (or shot from) before going to look: 1-2 s,
    /// different each life.
    fn hold_ticks(&self) -> u32 {
        64 + hash(self.mate() * 31 + self.lives) % 64
    }
}

/// Take in this tick's sights, hits and noises.
pub(super) fn notice(bot: &mut Bot, who: &Soldier, enemy: Option<&Sighting>) {
    let Soldier { me, pos, team, world, .. } = *who;
    let reaction = bot.reaction_ticks();
    let aware = &mut bot.aware;
    aware.retreat_wait = aware.retreat_wait.saturating_sub(1);
    aware.glance_wait = aware.glance_wait.saturating_sub(1);
    aware.attacker = aware.attacker.and_then(|(e, t)| (t > 1).then(|| (e, t - 1)));
    // Dead: no longer a worry.
    let alive = |e: Entity| world.players.iter().any(|p| p.entity == e && p.alive);
    aware.contact = aware.contact.filter(|c| alive(c.who)).map(|c| Contact { age: c.age + 1, delay: c.delay.saturating_sub(1), ..c });
    if let Some(e) = enemy {
        // Someone it was expecting: quicker to react.
        if bot.combat.seen == 0 && aware.contact.is_some_and(|c| c.who == e.entity && c.delay == 0 && c.age < 192) {
            bot.combat.seen = reaction / 2;
        }
        // (A little further the way they were going. Vehicles aren't looked for on foot.)
        aware.contact = e.vehicle.is_none().then(|| Contact {
            who: e.entity,
            at: e.at + e.vel.with_y(0.0) * 0.25,
            seen_from: pos,
            age: 0,
            delay: 0,
            hit: false,
            arrived: 0,
        });
    }
    for h in world.hits.iter().filter(|h| h.victim == me) {
        if !world.players.iter().any(|p| p.entity == h.attacker && p.team != team && p.alive) {
            continue;
        }
        aware.attacker = Some((h.attacker, 128));
        if enemy.is_none() {
            // (Already turning to them: a second hit doesn't put it off.)
            let delay = aware.contact.filter(|c| c.hit).map_or(reaction / 2, |c| c.delay);
            aware.contact = Some(Contact { who: h.attacker, at: h.from, seen_from: pos, age: 0, delay, hit: true, arrived: 0 });
        }
    }
    // The person it's with: whoever hits them is its problem too, it looks where they're shooting,
    // and at the enemies they point out.
    if enemy.is_none()
        && aware.contact.is_none()
        && let Some(lead) = bot.following.and_then(|f| world.players.iter().find(|p| p.entity == f))
        && lead.body.distance(pos) < GUNFIRE_RANGE
    {
        let foe = |e: Entity| world.players.iter().find(|p| p.entity == e && p.team != team && p.alive);
        let pinged = world.orders.iter().find_map(|o| match o.ask {
            Ask::Enemy(peer) if o.by == lead.entity => world.players.iter().find(|p| p.peer == peer && p.vehicle.is_none()).map(|p| (p.entity, o.at)),
            _ => None,
        });
        let told = world.hits.iter().find(|h| h.victim == lead.entity).map(|h| (h.attacker, h.from)).or(pinged);
        if let Some((e, at)) = told.filter(|(e, _)| foe(*e).is_some()) {
            aware.contact = Some(Contact { who: e, at, seen_from: pos, age: 0, delay: reaction, hit: false, arrived: 0 });
            aware.attacker = aware.attacker.or(Some((e, 128)));
        } else if aware.glance.is_none() && world.noises.iter().any(|(t, at)| *t == team && at.distance(lead.body) < 0.5) {
            aware.glance = Some((lead.body + look_direction(&lead.look) * 40.0, reaction, 48));
        }
    }
    // Gunfire: look towards the nearest now and then.
    aware.glance = aware.glance.and_then(|(at, delay, left)| match (delay, left) {
        (_, 0) => None,
        (0, _) => Some((at, 0, left - 1)),
        _ => Some((at, delay - 1, left)),
    });
    if aware.glance_wait == 0 && enemy.is_none() {
        let nearest = world
            .noises
            .iter()
            .filter(|(t, at)| *t != team && at.distance(pos) < GUNFIRE_RANGE)
            .min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos)));
        if let Some((_, at)) = nearest {
            bot.aware.glance = Some((*at, reaction, 48));
            bot.aware.glance_wait = 64 * 5 + hash(bot.ticks + bot.mate()) % (64 * 4);
        }
    }
}

/// Where it's glancing (towards gunfire), if it is.
pub(super) fn glancing_at(bot: &Bot) -> Option<Vec3> {
    bot.aware.glance.filter(|(_, delay, _)| *delay == 0).map(|(at, ..)| at)
}

/// Losing a fight (badly hurt, or outnumbered), or out of bullets in the open: pick somewhere out
/// of the enemy's sight to fall back to.
pub(super) fn consider_retreat(bot: &mut Bot, who: &Soldier, enemy: &Sighting) {
    let Soldier { me, pos, eye, health, weapon, team, world, .. } = *who;
    if bot.aware.retreat.is_some()
        || bot.aware.retreat_wait > 0
        || bot.skills().level < 2
        || bot.combat.steering_rocket
        // Too close to turn your back on.
        || enemy.dist < 9.0
    {
        return;
    }
    // One in four fights to the end.
    let brave = hash(bot.mate() * 17 + bot.lives).is_multiple_of(4);
    let hurt = health.hp < HURT && !brave;
    let reload = weapon.ammo == 0 && weapon.reserve > 0 && weapon.kind.spec().magazine > 4 && bot.cover.spot.is_none();
    let outnumbered = || {
        let near = |p: &&PlayerInfo, d: f32| p.entity != me && p.alive && p.body.distance(eye) < d;
        let mates = world.players.iter().filter(|p| near(p, 20.0) && p.team == team).count();
        let facing = world.players.iter().filter(|p| near(p, 40.0) && p.team != team && level_hit(eye, p.body, world.rubble).is_none()).count();
        facing >= mates + 3
    };
    if !(hurt || reload || (!brave && (bot.ticks + bot.mate()).is_multiple_of(32) && outnumbered())) {
        return;
    }
    let only_reload = reload && !hurt;
    match pick_hiding(pos, enemy.at + Vec3::Y * 0.5, if only_reload { 7.0 } else { 14.0 }, world.rubble) {
        Some(spot) => {
            bot.aware.retreat = Some(Retreat { spot, ticks: 0, held: 0, reload: only_reload });
            bot.cover.spot = None;
        }
        None => bot.aware.retreat_wait = 96,
    }
}

/// The nearest place out of sight of `threat` (an eye), rather away from it than towards it.
pub(super) fn pick_hiding(pos: Vec3, threat: Vec3, radius: f32, rubble: &Rubble) -> Option<Vec3> {
    let nav = shared::nav::nav();
    let index = shared::nav::block_index();
    let here = threat.distance(pos);
    let mut spots: Vec<(f32, Vec3)> = nav
        .nodes_near(pos, radius)
        .into_iter()
        .map(|i| nav.nodes[i as usize])
        .filter(|n| !n.water && (n.pos.y - pos.y).abs() < 1.5)
        .map(|n| (n.pos.distance(pos) + (here - threat.distance(n.pos)).max(0.0) * 2.0, n.pos))
        .collect();
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    // (The quick check is against the intact level; then make sure what hides it still stands.)
    let hidden = |p: Vec3| {
        let head = p + Vec3::Y * EYE_HEIGHT;
        // (With a bit to spare either side: it won't stand exactly there.)
        let side = (p - threat).cross(Vec3::Y).normalize_or_zero() * 0.6;
        let heads = [head, head + side, head - side];
        heads.iter().all(|h| !index.line_clear(threat, *h)) && heads.iter().all(|h| level_hit(threat, *h, rubble).is_some())
    };
    // And it has to be a short run, not round the far side of a wall: past the enemy, perhaps.
    let from = nav.node_at(pos)?;
    let short_run = |p: Vec3| {
        let Some(path) = nav.node_at(p).and_then(|to| nav.path(from, to, 400)) else {
            return false;
        };
        let at = |i: &u32| nav.nodes[*i as usize].pos;
        let length: f32 = path.windows(2).map(|w| at(&w[0]).distance(at(&w[1]))).sum();
        length < p.distance(pos) * 1.4 + 2.0 && path.iter().all(|i| at(i).distance(threat) > here * 0.7)
    };
    spots.into_iter().map(|(_, p)| p).filter(|p| hidden(*p)).step_by(3).take(8).find(|p| short_run(*p))
}

/// Falling back: run for it (back turned: a chance to finish it off), then reload or patch itself
/// up facing the way they'd come. `None` once it's done.
pub(super) fn fall_back(bot: &mut Bot, who: &Soldier, enemy: Option<&Sighting>) -> Option<PlayerInput> {
    let Soldier { pos, eye, health, weapon, class, world, .. } = *who;
    let mut r = bot.aware.retreat?;
    r.ticks += 1;
    let mut input = PlayerInput::default();
    let there = (r.spot - pos).xz().length() < 0.5;
    let medic = class == Class::Medic && health.hp < 80;
    // Found by them there, right on top of it on the way, or can't get there: turn and fight.
    let caught = enemy.is_some_and(|e| r.held > 0 || e.dist < 7.0);
    let rested = if r.reload { weapon.ammo > 0 } else { r.held > 64 * if medic { 8 } else { 3 } };
    if caught || (r.held > 0 && rested) || (r.held == 0 && r.ticks > 64 * 4) || r.held > 64 * 8 {
        bot.aware.retreat = None;
        bot.aware.retreat_wait = 64 * if r.reload { 3 } else { 12 };
        // Then back to where they were.
        let hold = bot.hold_ticks();
        if let Some(c) = &mut bot.aware.contact {
            c.age = c.age.min(hold);
        }
        return None;
    }
    if there || r.held > 0 {
        r.held += 1;
        if let Some(c) = bot.aware.contact {
            bot.aim = turn_towards(bot.aim, look_at(eye, c.at), TURN_FIGHT);
        }
        input.reload = weapon.ammo < weapon.kind.spec().magazine;
        input.gadget = medic;
    } else {
        let (next, jump) = next_step(bot, pos, Dest::Spot(r.spot), world);
        bot.aim = turn_towards(bot.aim, look_at(eye, next.with_y(eye.y)), TURN_WALK);
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, next);
        input.sprint = input.forward > 0;
        input.jump = jump;
        input.reload = weapon.ammo == 0;
        unstick(bot, &mut input);
    }
    bot.aware.retreat = Some(r);
    input.look = bot.aim;
    Some(input)
}

/// Lost sight of someone, or hit by someone unseen: watch the place, flush them out with a
/// grenade, go and look, look about there, and give up. `None` when there's nothing to do about.
pub(super) fn hunt(bot: &mut Bot, who: &Soldier, goal: Goal) -> Option<PlayerInput> {
    let Soldier { pos, eye, health, weapon, class, gadget, world, .. } = *who;
    let c = bot.aware.contact?;
    if c.delay > 0 {
        return None;
    }
    let level = bot.skills().level;
    let dist = c.at.distance(eye);
    let hold = bot.hold_ticks();
    let mut input = PlayerInput::default();
    let hurt = matches!(goal, Goal::Errand(_)) && health.hp < 45;
    // Flankers slip on, and the badly hurt go for their health pack, unless someone's shooting at
    // them; recruits only ever turn round.
    let bothered = c.hit || (level >= 2 && !hurt && (bot.role != Role::Flank || dist < 15.0));
    // The person it's with has moved on.
    let left_behind = bot.squad.lead.is_some_and(|(at, moving)| at.distance(pos) > if moving { 14.0 } else { 24.0 });
    if shared::terrain::is_swimming(pos) || !bothered || weapon.is_dry() || (left_behind && matches!(goal, Goal::Beside(_))) {
        bot.aware.contact = None;
        return None;
    }
    if c.age < hold {
        bot.aim = turn_towards(bot.aim, look_at(eye, c.at), TURN_FIGHT * if c.hit { 1.5 } else { 1.0 });
        input.look = bot.aim;
        // Under fire from somewhere: keep moving. Otherwise stand and watch.
        if c.hit {
            input.strafe = if (bot.ticks / (40 + bot.mate() % 20)).is_multiple_of(2) { bot.hand } else { -bot.hand };
            if !nav_walkable_beside(pos, bot.aim.yaw, input.strafe, world.rubble) {
                input.strafe = 0;
            }
        }
        // Its own sidestep took them out of view: a step back to where it could see them.
        let back = (c.seen_from - pos).with_y(0.0).length();
        if !c.hit && c.age > 16 && (0.3..4.0).contains(&back) && weapon.ammo > 0 && health.hp >= HURT {
            (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, c.seen_from);
        }
        bot.walk.recover = 0;
        input.reload = weapon.ammo < weapon.kind.spec().magazine / 2;
        let throw = class == Class::Assault
            && level >= 2
            && !c.hit
            && c.age > hold / 2
            && gadget.charges > 0
            && bot.gadget_wait == 0
            && (12.0..26.0).contains(&dist)
            && aim_error(bot.aim, look_at(eye, c.at)) < 0.06
            && hash(bot.mate() + bot.lives * 7 + bot.ticks / 256).is_multiple_of(2);
        if throw {
            input.look.pitch += 0.12 + dist * 0.008;
            input.gadget = true;
            bot.gadget_wait = 400;
        }
        // A medic patches itself up while it's quiet.
        input.gadget |= class == Class::Medic && !c.hit && health.hp < 75;
        return Some(input);
    }
    // Go and look? Not far, not hurt, not with a marksman rifle, and not leaving the point it's on.
    let feet = c.at - Vec3::Y * 1.1;
    let keeps_to_goal = goal.point().is_some_and(|_| goal.reached(pos)) && (feet - goal.pos()).xz().length() > goal.radius() + 8.0;
    let search = level >= 2
        && class != Class::Recon
        && health.hp >= 45
        && dist < if bot.role == Role::Defend { 15.0 } else { SEARCH_RANGE }
        && !keeps_to_goal
        && c.age < hold + SEARCH_TICKS
        && c.arrived < 80;
    if !search {
        bot.aware.contact = None;
        return None;
    }
    let sees_it = level_hit(eye, c.at, world.rubble).is_none();
    if c.arrived > 0 || (sees_it && dist < 6.0) || (feet - pos).xz().length() < 1.5 {
        // Nobody here: look one way, then the other.
        let base = look_at(pos, feet).yaw;
        let side = f32::from(bot.hand) * if c.arrived < 40 { 1.2 } else { -1.2 };
        bot.aim = turn_towards(bot.aim, Look { yaw: if c.arrived == 0 { base } else { bot.walk.wander_yaw + side }, pitch: 0.0 }, TURN_FIGHT);
        if c.arrived == 0 {
            bot.walk.wander_yaw = base;
        }
        bot.aware.contact = Some(Contact { arrived: c.arrived + 1, ..c });
    } else {
        let (next, jump) = next_step(bot, pos, Dest::Spot(feet), world);
        if bot.route.failed {
            bot.aware.contact = None;
            return None;
        }
        // Gun on the spot when it's near or in view; else watching where it's going.
        let at = if sees_it || dist < 10.0 { c.at } else { next.with_y(eye.y) };
        bot.aim = turn_towards(bot.aim, look_at(eye, at), TURN_FIGHT);
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, next);
        input.jump = jump;
        unstick(bot, &mut input);
    }
    input.look = bot.aim;
    Some(input)
}

/// Not moving when it means to: sidestep and jump.
fn unstick(bot: &Bot, input: &mut PlayerInput) {
    if bot.walk.recover > 0 {
        input.strafe = bot.hand;
        input.jump = true;
    }
}

/// Whether there's ground to sidestep onto.
fn nav_walkable_beside(pos: Vec3, yaw: f32, strafe: i8, rubble: &Rubble) -> bool {
    let step = Quat::from_rotation_y(yaw) * Vec3::X * f32::from(strafe) * 3.0;
    nav_walkable(pos.x + step.x, pos.z + step.z, rubble)
}

/// Fair fights: of the bots after one human on foot, only `MAX_ON_HUMAN` shoot straight; the rest
/// fire wide (`wobble`) until one of those loses them. Against other bots they all do, so the
/// balance tool's matches aren't affected.
pub(super) fn share_out_humans<'a>(bots: impl Iterator<Item = Mut<'a, Bot>>, players: &[PlayerInfo]) {
    let mut after: Vec<(Entity, Mut<Bot>)> = bots
        .filter_map(|mut b| {
            let human = b.combat.target.filter(|t| players.iter().any(|p| p.entity == *t && p.human && p.vehicle.is_none()));
            if human.is_none() {
                b.combat.straight = None;
                b.combat.wide = false;
            }
            human.map(|h| (h, b))
        })
        .collect();
    let mut taken: Vec<Entity> = after.iter().filter(|(h, b)| b.combat.straight == Some(*h)).map(|(h, _)| *h).collect();
    for (human, bot) in &mut after {
        if bot.combat.straight != Some(*human) {
            let free = taken.iter().filter(|h| *h == human).count() < MAX_ON_HUMAN;
            bot.combat.straight = free.then_some(*human);
            if free {
                taken.push(*human);
            }
        }
        bot.combat.wide = bot.combat.straight.is_none();
    }
}

//! Playing together. The bots of a team go about in squads of three with a role and an objective
//! between them, waiting for each other on the way in. A person gets one or two of them as their
//! own: these follow their lead, watch their back, patch them up, ride with them, and do what they
//! ping.

use super::*;

/// How many bots go about together.
pub(super) const SQUAD: u32 = 3;
/// The most bots that follow one person.
pub const MAX_ESCORTS: usize = 2;
/// How near a bot has to be to take up with someone, and how far off it loses them.
const JOIN_RANGE: f32 = 60.0;
const LEASH: f32 = 75.0;
/// ...and how near them somewhere to spawn has to be, for one that's dead.
const SPAWN_RANGE: f32 = 100.0;
/// The furthest a "here" ping sends them.
const GO_RANGE: f32 = 60.0;
/// Someone who hasn't moved, looked about or done anything for this long isn't leading anyone.
const IDLE_TICKS: u32 = 64 * 40;
/// How long a dead leader's bots wait for them before getting on with it.
const MOURN_TICKS: u32 = 64 * 15;
/// Standing still this long: spread out and watch, rather than waiting to move on.
const SETTLE_TICKS: u32 = 96;
/// The longest a squad waits for its stragglers on the way to one objective.
const REGROUP_TICKS: u32 = 64 * 5;

/// Its part in the squad, this life.
#[derive(Default)]
pub(super) struct Mate {
    /// Which of the person's followers it is.
    nth: u32,
    /// Its squad's number in the team.
    pub(super) number: u32,
    /// Where the person it's following is, and whether they're on the move (None: nobody).
    pub(super) lead: Option<(Vec3, bool)>,
    /// Its place by them, and where they were (and whether settled) when it picked it.
    slot: Option<(Vec3, Vec3, bool)>,
    /// A medic, patching them up.
    healing: bool,
    /// On its way to its place (not just a step or two off it).
    moving: bool,
    /// Ticks it's waited for the others on the way to an objective, and which.
    waited: (usize, u32),
    pub(super) waiting: bool,
}

impl Mate {
    pub(super) fn next_life(&self) -> Self {
        Self { nth: self.nth, number: self.number, ..default() }
    }
}

/// Which squad each bot's in. A team of only two or three each go their own way: all in one place,
/// they'd leave the rest of the map to the other side.
pub(super) fn join_squads<'a>(bots: impl Iterator<Item = (Mut<'a, Bot>, Team)>) {
    let mut bots: Vec<_> = bots.collect();
    for team in [Team::Cobalt, Team::Ember] {
        let few = bots.iter().filter(|b| b.1 == team).count() <= SQUAD as usize;
        for (bot, _) in bots.iter_mut().filter(|b| b.1 == team) {
            bot.squad.number = if few { bot.mate() } else { bot.mate() / SQUAD };
        }
    }
}

/// A person bots can follow.
#[derive(Clone, Copy)]
pub(super) struct Lead {
    pub(super) who: Entity,
    team: Team,
    pub(super) pos: Vec3,
    pub(super) alive: bool,
    vehicle: Option<Entity>,
    /// The way they're going, worked out every couple of metres (not where they're looking:
    /// followers would swing about behind every glance).
    heading: Vec3,
    anchor: Vec3,
    /// Ticks since they last got anywhere; did anything at all; or died.
    still: u32,
    idle: u32,
    dead: u32,
    look: Look,
    /// Which way they were looking when they settled.
    watch: f32,
}

impl Lead {
    fn settled(&self) -> bool {
        self.still > SETTLE_TICKS
    }
}

/// A bot, as its team knows it.
#[derive(Clone, Copy)]
pub(super) struct Member {
    pub(super) entity: Entity,
    pub(super) team: Team,
    mate: u32,
    squad: u32,
    pos: Vec3,
    alive: bool,
    on_foot: bool,
    following: bool,
}

impl Member {
    pub(super) fn new(entity: Entity, bot: &Bot, team: Team, pos: Vec3, alive: bool, on_foot: bool) -> Self {
        Self { entity, team, mate: bot.mate(), squad: bot.squad(), pos, alive, on_foot, following: bot.following.is_some() }
    }
}

/// What a squad's doing.
pub(super) struct Plan {
    pub(super) team: Team,
    pub(super) squad: u32,
    pub(super) role: Role,
    pub(super) goal: usize,
    /// Someone's told them to.
    pub(super) ordered: bool,
    /// Who decides (and says so).
    pub(super) leader: Option<Entity>,
    /// It's just changed its mind about where to go.
    pub(super) news: bool,
}

/// Keep track of the people: where they're going, and whether they're there at all.
pub(super) fn watch_leads(leads: &mut Vec<Lead>, players: &[PlayerInfo]) {
    leads.retain(|l| players.iter().any(|p| p.entity == l.who && p.team == l.team));
    for p in players.iter().filter(|p| p.human) {
        let pos = p.body - Vec3::Y * 1.1;
        let i = leads.iter().position(|l| l.who == p.entity).unwrap_or_else(|| {
            let heading = look_direction(&Look { yaw: p.look.yaw, pitch: 0.0 });
            leads.push(Lead {
                who: p.entity, team: p.team, pos, alive: p.alive, vehicle: p.vehicle, heading, anchor: pos,
                still: 0, idle: 0, dead: 0, look: p.look, watch: p.look.yaw,
            });
            leads.len() - 1
        });
        let l = &mut leads[i];
        let step = (pos - l.anchor).with_y(0.0);
        if step.length() > 1.5 {
            l.heading = step.normalize();
            l.anchor = pos;
            l.still = 0;
        } else {
            l.still += 1;
        }
        if l.still == SETTLE_TICKS {
            l.watch = p.look.yaw;
        }
        l.idle = if l.look != p.look || l.pos.distance(pos) > 0.01 { 0 } else { l.idle + 1 };
        l.dead = if p.alive { 0 } else { l.dead + 1 };
        (l.pos, l.alive, l.vehicle, l.look) = (pos, p.alive, p.vehicle, p.look);
    }
}

/// Who follows whom. They stick with someone until one of them's gone, too far off, or it's
/// pointless; a person short of followers gets the nearest, or one waiting to respawn (a medic by preference, and not
/// a marksman), but never more than half their team's bots between them all.
pub(super) fn assign_escorts<'a>(bots: impl Iterator<Item = (Mut<'a, Bot>, Team, Class, Vec3, bool, Option<Entity>)>, leads: &[Lead], orders: &[Order], owner: &[Option<Team>; POINT_COUNT], attacked: &[bool; POINT_COUNT]) {
    // Whether a dead bot would come back anywhere near them.
    let by_spawn = |l: &Lead| {
        (0..POINT_COUNT).any(|i| {
            owner[i] == Some(l.team) && (!attacked[i] || points()[i].home.is_some()) && points()[i].pos.distance(l.pos) < SPAWN_RANGE
        })
    };
    let mut bots: Vec<_> = bots.collect();
    for (bot, team, _, pos, alive, seat) in &mut bots {
        let Some(who) = bot.following else { continue };
        let ordered = orders.iter().any(|o| o.by == who && o.is_task());
        let keep = leads.iter().find(|l| l.who == who && l.team == *team).is_some_and(|l| {
            let far = l.pos.distance(*pos);
            let near = if *alive { far < LEASH || ordered || bot.resupplying } else { by_spawn(l) };
            let elsewhere = seat.is_some() && *seat != l.vehicle && far > 40.0;
            if l.alive { near && !elsewhere && l.idle < IDLE_TICKS } else { l.dead < MOURN_TICKS }
        });
        if !keep {
            bot.following = None;
        }
    }
    for l in leads {
        let people = leads.iter().filter(|o| o.team == l.team).count();
        let team_bots = bots.iter().filter(|b| b.1 == l.team).count();
        let wanted = (team_bots / (2 * people)).clamp(1, MAX_ESCORTS);
        let mut have: Vec<usize> = (0..bots.len()).filter(|&i| bots[i].0.following == Some(l.who)).collect();
        while have.len() < wanted && l.alive && l.vehicle.is_none() && l.idle < IDLE_TICKS {
            let medic = have.iter().any(|&i| bots[i].2 == Class::Medic);
            let score = |i: usize| {
                let (_, _, class, pos, alive, _) = &bots[i];
                let suits = match class {
                    Class::Medic if !medic => -25.0,
                    Class::Recon => 25.0,
                    _ => 0.0,
                };
                // (Someone about to come back: as good as someone a little way off.)
                suits + if *alive { pos.distance(l.pos) } else { SPAWN_RANGE / 2.0 }
            };
            let best = (0..bots.len())
                .filter(|&i| {
                    let (bot, team, _, pos, alive, seat) = &bots[i];
                    let near = if *alive { seat.is_none() && bot.ride.is_none() && pos.distance(l.pos) < JOIN_RANGE } else { by_spawn(l) };
                    *team == l.team && bot.following.is_none() && near
                })
                .min_by(|&a, &b| score(a).total_cmp(&score(b)));
            let Some(i) = best else { break };
            bots[i].0.following = Some(l.who);
            have.push(i);
        }
        for (n, i) in have.into_iter().enumerate() {
            if bots[i].0.squad.nth != n as u32 {
                bots[i].0.squad.nth = n as u32;
                bots[i].0.squad.slot = None;
            }
        }
    }
}

/// Each squad's role and objective. It sticks with an objective until it's done or the role
/// changes: re-picking all the time makes bots dither between two points about as far away as
/// each other.
pub(super) fn make_plans(plans: &mut Vec<Plan>, period: u32, orders: &[Order], world: &Situation) {
    let free = |m: &&Member| !m.following;
    let mut squads: Vec<(Team, u32)> = world.members.iter().filter(free).map(|m| (m.team, m.squad)).collect();
    squads.sort_by_key(|(t, s)| (t.index(), *s));
    squads.dedup();
    plans.retain(|p| squads.contains(&(p.team, p.squad)));
    // Each squad's leader, if anyone's alive: the first who's on foot, by preference.
    let leader = |team: Team, squad: u32| {
        world.members.iter().filter(free).filter(|m| (m.team, m.squad) == (team, squad) && m.alive).min_by_key(|m| (!m.on_foot, m.mate))
    };
    for &(team, squad) in &squads {
        // (A team of one squad has nobody to spare for guarding.)
        let alone = squads.iter().filter(|s| s.0 == team).count() == 1;
        let role = match role_for(squad, period) {
            Role::Defend if alone => Role::Assault,
            r => r,
        };
        let boss = leader(team, squad);
        let i = plans.iter().position(|p| (p.team, p.squad) == (team, squad)).unwrap_or_else(|| {
            plans.push(Plan { team, squad, role, goal: usize::MAX, ordered: false, leader: None, news: false });
            plans.len() - 1
        });
        let before = plans[i].goal;
        let mut goal = before;
        // (Wiped out: they think again when they're back.)
        let fresh = before == usize::MAX || plans[i].role != role || (plans[i].leader.is_none() && boss.is_some());
        if fresh || !still_wanted(role, team, before, world) {
            let at = boss.map(|m| m.pos).unwrap_or(points()[home_point(team)].pos);
            goal = objective(role, team, at, squad, world);
        }
        // A person's order: the squad nearest the place takes it up, and any others about whose
        // job it is.
        let near = |o: &Order, m: &Member| o.at.distance(m.pos);
        let order = boss.and_then(|b| {
            orders
                .iter()
                .filter(|o| o.team == team && near(o, b) < ORDER_RANGE)
                .filter_map(|o| match o.ask {
                    Ask::Attack(p) if world.owner[p] != Some(team) => Some((o, p, false)),
                    Ask::Defend(p) => Some((o, p, true)),
                    _ => None,
                })
                .filter(|(o, _, defend)| {
                    let nearest = squads.iter().filter(|s| s.0 == team).filter_map(|s| leader(team, s.1)).all(|m| near(o, m) >= near(o, b));
                    nearest || *defend == (role == Role::Defend)
                })
                .max_by_key(|(o, ..)| o.ttl)
                .map(|(_, p, _)| p)
        });
        let p = &mut plans[i];
        *p = Plan {
            team,
            squad,
            role,
            goal: order.unwrap_or(goal),
            ordered: order.is_some(),
            leader: boss.map(|m| m.entity),
            news: before != usize::MAX && before != order.unwrap_or(goal),
        };
    }
}

/// Following someone: where to be, and as what. `None`: nobody to follow (they're dead, say).
pub(super) fn escort_goal(bot: &mut Bot, pos: Vec3, team: Team, class: Class, world: &Situation) -> Option<(Goal, Role)> {
    let lead = bot.following.and_then(|f| world.leads.iter().find(|l| l.who == f && l.alive)).copied();
    bot.squad.lead = lead.map(|l| (l.pos, !l.settled()));
    let lead = lead?;
    // What they've pinged comes first.
    let order = world.orders.iter().filter(|o| o.by == lead.who && o.is_task()).max_by_key(|o| o.ttl);
    match order.map(|o| (o.ask, o.at)) {
        Some((Ask::Attack(p), _)) if world.owner[p] != Some(team) => return Some((Goal::Point(p), Role::Assault)),
        Some((Ask::Defend(p), _)) => return Some((Goal::Point(p), Role::Defend)),
        // (A mark at their feet is "to me", and one far off only something to see.)
        Some((Ask::Go, at)) if (5.0..GO_RANGE).contains(&at.distance(lead.pos)) => {
            if bot.squad.slot.is_none_or(|(_, from, _)| from != at) {
                let side = Vec3::X * if bot.squad.nth == 0 { 2.0 } else { -2.0 };
                bot.squad.slot = Some((open_spot(at, at + side, 6.0), at, true));
            }
            bot.squad.lead = Some((at, false));
            return bot.squad.slot.map(|(s, ..)| (Goal::Beside(s), Role::Assault));
        }
        _ => {}
    }
    // Hurt or out of ammo, and it can help: right up to them. An engineer, to their vehicle.
    if let Some(p) = world.players.iter().find(|p| p.entity == lead.who) {
        // (Started: all the way, not just off the danger mark.)
        bot.squad.healing = class == Class::Medic && p.vehicle.is_none() && p.hp < if bot.squad.healing { shared::weapon::MAX_HEALTH } else { 80 };
        if bot.squad.healing || (class == Class::Medic && p.vehicle.is_none() && p.short) {
            return Some((Goal::Beside(lead.pos), Role::Assault));
        }
        let ride = world.vehicles.iter().find(|v| Some(v.entity) == p.vehicle);
        if class == Class::Engineer
            && let Some(v) = ride.filter(|v| v.hull < v.kind.max_health() && v.vel.length() < 2.0 && v.pos.distance(pos) < 30.0)
        {
            return Some((Goal::Beside(v.pos), Role::Assault));
        }
    }
    // A place by them: picked again when they've moved on, or settled down.
    let settled = lead.settled();
    if bot.squad.slot.is_none_or(|(_, from, was)| from.distance(lead.anchor) > 1.0 || was != settled) {
        let side = lead.heading.cross(Vec3::Y) * if bot.squad.nth == 0 { 1.0 } else { -1.0 };
        let spot = if settled { guard_spot(lead.pos, side) } else { open_spot(lead.pos, lead.pos - lead.heading * 3.5 + side * 4.0, 7.0) };
        bot.squad.slot = Some((spot, lead.anchor, settled));
    }
    bot.squad.slot.map(|(s, ..)| (Goal::Beside(s), Role::Assault))
}

/// The nearest place to `want` that's on the same level as someone at `lead`, in their sight.
fn open_spot(lead: Vec3, want: Vec3, reach: f32) -> Vec3 {
    let nav = shared::nav::nav();
    let index = shared::nav::block_index();
    let mut spots: Vec<Vec3> = nav
        .nodes_near(want, reach)
        .into_iter()
        .map(|i| nav.nodes[i as usize])
        .filter(|n| !n.water && (n.pos.y - lead.y).abs() < 2.0)
        .map(|n| n.pos)
        .collect();
    spots.sort_by(|a, b| a.distance(want).total_cmp(&b.distance(want)));
    let up = Vec3::Y * EYE_HEIGHT;
    spots.into_iter().take(60).find(|p| index.line_clear(lead + up, *p + up)).unwrap_or(lead)
}

/// Somewhere to stand guard by someone who's stopped: cover on its side of them if there is any.
fn guard_spot(lead: Vec3, side: Vec3) -> Vec3 {
    let nav = shared::nav::nav();
    let index = shared::nav::block_index();
    let up = Vec3::Y * EYE_HEIGHT;
    let want = lead + side * 5.0;
    shared::nav::cover()
        .near(lead, 9.0)
        .into_iter()
        .map(|i| nav.nodes[i as usize].pos)
        .filter(|p| (p.y - lead.y).abs() < 1.0 && (*p - lead).dot(side) > 2.0 && index.line_clear(lead + up, *p + up))
        .min_by(|a, b| a.distance(want).total_cmp(&b.distance(want)))
        .unwrap_or_else(|| open_spot(lead, want, 6.0))
}

/// Beside someone, with nobody to fight: keep up with them, help them, and watch their back.
pub(super) fn keep_beside(bot: &mut Bot, who: &Soldier, at: Vec3, next: Vec3, jump: bool, recovering: bool) -> PlayerInput {
    let Soldier { pos, eye, weapon, class, world, .. } = *who;
    let mut input = PlayerInput::default();
    let off = (at - pos).with_y(0.0).length();
    let lead = bot.following.and_then(|f| world.leads.iter().find(|l| l.who == f)).copied();
    let person = lead.and_then(|l| world.players.iter().find(|p| p.entity == l.who));
    // (Right up to someone it's helping, but not into them.)
    let helping = lead.is_some_and(|l| l.pos.distance(at) < 0.1 || person.is_some_and(|p| p.vehicle.is_some()));
    let near = if helping { 2.5 } else { 0.8 };
    bot.squad.moving = off > if bot.squad.moving { near } else { near + 1.7 };
    if bot.squad.moving {
        let glance = glancing_at(bot).map(|g| Look { yaw: look_at(pos, g).yaw, pitch: 0.0 });
        let wanted = glance.unwrap_or(Look { yaw: look_at(eye, next).yaw, pitch: 0.0 });
        bot.aim = turn_towards(bot.aim, wanted, TURN_WALK);
        (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, next);
        input.sprint = input.forward > 0 && (off > 5.0 || person.is_some_and(|p| p.vel.length() > 7.0));
        input.jump = jump;
        if recovering {
            input.strafe = bot.hand;
            input.jump = true;
        }
    } else {
        bot.walk.recover = 0;
        // One watches ahead, the other behind, each looking about.
        let base = lead.map_or(bot.aim.yaw, |l| if l.settled() { l.watch } else { look_at(Vec3::ZERO, l.heading).yaw });
        let sweep = (hash(bot.ticks / 160 + bot.index * 31) % 100) as f32 / 100.0 - 0.5;
        let yaw = base + if bot.squad.nth == 0 { 0.5 } else { core::f32::consts::PI } + sweep * 1.4;
        let wanted = match (glancing_at(bot), person) {
            (Some(g), _) => look_at(eye, g).yaw,
            (None, Some(p)) if helping => look_at(pos, p.body).yaw,
            _ => yaw,
        };
        bot.aim = turn_towards(bot.aim, Look { yaw: wanted, pitch: 0.0 }, TURN_WALK);
        // Out of their way.
        if let Some(l) = lead.filter(|l| !helping && (l.pos - pos).with_y(0.0).length() < 1.4) {
            let away = l.heading.cross(Vec3::Y) * if bot.squad.nth == 0 { 1.0 } else { -1.0 };
            (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, pos + away);
        }
    }
    let reach = person.is_some_and(|p| p.body.distance(pos + Vec3::Y) < SUPPORT_RANGE);
    input.gadget = class == Class::Medic && reach && (bot.squad.healing || person.is_some_and(|p| p.short));
    input.reload = weapon.ammo < weapon.kind.spec().magazine / 2;
    input.look = bot.aim;
    input
}

/// The person it's following has got into something with a seat going: get in too.
pub(super) fn ride_with(bot: &Bot, pos: Vec3, world: &Situation) -> Option<Entity> {
    let lead = world.leads.iter().find(|l| Some(l.who) == bot.following)?;
    let v = world.vehicles.iter().find(|v| Some(v.entity) == lead.vehicle)?;
    let claims = world.gunner_claims.iter().filter(|c| **c == v.entity).count();
    let low = v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT;
    (low && claims < v.free_seats && v.pos.distance(pos) < 30.0).then_some(v.entity)
}

/// How it should go along with its squad, on its way to a point.
pub(super) enum Pace {
    Run,
    /// Ahead of the others: let them catch up.
    Walk,
    /// Nearly there, without them: wait a moment, all go in together.
    Wait,
}

pub(super) fn pace(bot: &mut Bot, who: &Soldier, goal: Goal) -> Pace {
    let Soldier { me, pos, team, world, .. } = *who;
    bot.squad.waiting = false;
    let (Some(point), None) = (goal.point(), bot.following) else {
        return Pace::Run;
    };
    if bot.squad.waited.0 != point {
        bot.squad.waited = (point, 0);
    }
    let field = &world.fields.direct[point];
    let left = |at: Vec3| shared::nav::nav().node_at(at).map(|n| field.dist[n as usize]).filter(|d| d.is_finite());
    let Some(mine) = left(pos) else {
        return Pace::Run;
    };
    let gap = world
        .members
        .iter()
        .filter(|m| m.entity != me && m.team == team && m.squad == bot.squad() && !m.following && m.alive && m.on_foot && m.pos.distance(pos) < 45.0)
        .filter_map(|m| left(m.pos))
        .fold(0.0, |gap: f32, l| gap.max(l - mine));
    let to_take = world.owner[point] != Some(team);
    if to_take && gap > 10.0 && (30.0..55.0).contains(&mine) && bot.squad.waited.1 < REGROUP_TICKS {
        bot.squad.waited.1 += 1;
        bot.squad.waiting = true;
        Pace::Wait
    } else if gap > 6.0 && mine > 25.0 {
        Pace::Walk
    } else {
        Pace::Run
    }
}

/// A teammate on foot it's all but treading on: which way to sidestep, facing `yaw`.
pub(super) fn elbow_room(bot: &Bot, who: &Soldier, yaw: f32) -> Option<i8> {
    let Soldier { me, pos, team, world, .. } = *who;
    let other = world
        .players
        .iter()
        .filter(|p| p.entity != me && p.alive && p.team == team && p.vehicle.is_none())
        .map(|p| p.body - Vec3::Y * 1.1 - pos)
        .filter(|d| d.length() < 2.5)
        .min_by(|a, b| a.length().total_cmp(&b.length()))?;
    let across = (Quat::from_rotation_y(-yaw) * other).x;
    Some(if across > 0.1 {
        -1
    } else if across < -0.1 {
        1
    } else if bot.mate().is_multiple_of(2) {
        bot.hand
    } else {
        -bot.hand
    })
}

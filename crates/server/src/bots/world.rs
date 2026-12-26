//! What the bots know about the world this tick, and what each of them can see of it.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct PlayerInfo {
    pub(super) entity: Entity,
    pub(super) team: Team,
    /// Centre of the body (where to aim).
    pub(super) body: Vec3,
    pub(super) vel: Vec3,
    pub(super) alive: bool,
    pub(super) hp: u16,
    /// The vehicle they're in.
    pub(super) vehicle: Option<Entity>,
    pub(super) peer: PeerId,
    /// A person, not a bot.
    pub(super) human: bool,
    pub(super) look: Look,
    /// Running low on ammo.
    pub(super) short: bool,
}

#[derive(Clone, Copy)]
pub(super) struct VehicleInfo {
    pub(super) entity: Entity,
    pub(super) kind: Vehicle,
    pub(super) pos: Vec3,
    pub(super) rot: Quat,
    pub(super) vel: Vec3,
    pub(super) hull: u16,
    pub(super) gun: VehicleWeapon,
    pub(super) driver: bool,
    /// The team of whoever is aboard, if anyone.
    pub(super) crew: Option<Team>,
    /// Its gunner's seat (the gunship's) is free, and the missiles on its racks.
    pub(super) gunner_wanted: bool,
    pub(super) missiles: u16,
    /// How many seats besides the driver's are free.
    pub(super) free_seats: usize,
}

pub(super) struct Situation<'a> {
    pub(super) players: &'a [PlayerInfo],
    pub(super) vehicles: &'a [VehicleInfo],
    pub(super) owner: [Option<Team>; POINT_COUNT],
    pub(super) attacked: [bool; POINT_COUNT],
    pub(super) rubble: &'a Rubble,
    pub(super) fields: &'a shared::nav::FieldSet,
    /// Planted charges: (owner, where).
    pub(super) charges: &'a [(Entity, Vec3)],
    /// Which health packs are taken, and where dropped ammo pouches are.
    pub(super) supply: SupplyState,
    pub(super) pouches: &'a [Vec3],
    /// Homing missiles in flight: (where, the vehicle they're after).
    pub(super) missiles: &'a [(Vec3, Entity)],
    /// Gunships a bot is on its way to, to be the gunner of.
    pub(super) gunner_claims: &'a [Entity],
    /// Players hit, and shots fired (by whose team, where the shooter was), since last tick.
    pub(super) hits: &'a [Hit],
    pub(super) noises: &'a [(Team, Vec3)],
    /// People, every bot, and what people have pinged.
    pub(super) leads: &'a [Lead],
    pub(super) members: &'a [Member],
    pub(super) orders: &'a [Order],
}

/// Half the field of view: 75 degrees either side of where it's looking.
pub(super) const FOV_COS: f32 = 0.26;
/// Enemies this close are noticed whichever way the bot faces.
pub(super) const HEARING: f32 = 8.0;

pub(super) struct Sighting {
    pub(super) entity: Entity,
    pub(super) at: Vec3,
    pub(super) vel: Vec3,
    pub(super) dist: f32,
    /// The vehicle they're in, if any.
    pub(super) vehicle: Option<Entity>,
}

/// The enemy to engage: someone in view (or close enough to hear) and in the clear. Sticks with
/// its current target while it can, unless someone else is shooting at it or gets right up to it.
pub(super) fn spot_enemy(bot: &Bot, me: Entity, team: Team, eye: Vec3, range: f32, world: &Situation) -> Option<Sighting> {
    let facing = look_direction(&bot.aim);
    let visible = |p: &PlayerInfo| {
        let to = p.body - eye;
        let dist = to.length();
        p.entity != me
            && p.alive
            && p.team != team
            && dist < range
            && (dist < HEARING || facing.dot(to / dist.max(1e-3)) > bot.skills().fov_cos)
            && level_hit(eye, p.body, world.rubble).is_none()
    };
    let sighting = |p: &PlayerInfo| Sighting { entity: p.entity, at: p.body, vel: p.vel, dist: p.body.distance(eye), vehicle: p.vehicle };
    if let Some(current) = bot.combat.target.and_then(|t| world.players.iter().find(|p| p.entity == t)).filter(|p| visible(p)) {
        let dist = current.body.distance(eye);
        let worse = |p: &&PlayerInfo| {
            let hit_us = bot.aware.attacker.is_some_and(|(a, _)| a == p.entity);
            p.entity != current.entity && dist > 12.0 && (hit_us || p.body.distance(eye) < dist.min(24.0) * 0.5)
        };
        // (They're now the current one, so it doesn't flit between two who are both hitting it
        // unless the first is still the last to have hit it.)
        let threat = world
            .players
            .iter()
            .filter(|p| worse(p) && visible(p))
            .min_by(|a, b| a.body.distance(eye).total_cmp(&b.body.distance(eye)));
        return Some(sighting(threat.unwrap_or(current)));
    }
    world
        .players
        .iter()
        .filter(|p| visible(p))
        .min_by(|a, b| a.body.distance(eye).total_cmp(&b.body.distance(eye)))
        .map(sighting)
}

/// The nearest enemy pilot of a lockable aircraft within missile range, in plain view.
pub(super) fn spot_aircraft(me: Entity, team: Team, eye: Vec3, world: &Situation) -> Option<Sighting> {
    world
        .players
        .iter()
        .filter(|p| p.entity != me && p.alive && p.team != team)
        .filter_map(|p| {
            let v = world.vehicles.iter().find(|v| Some(v.entity) == p.vehicle && v.driver)?;
            let dist = v.pos.distance(eye);
            (shared::lockon::lockable(v.kind, v.pos) && dist < 150.0 && level_hit(eye, v.pos, world.rubble).is_none())
                .then_some(Sighting { entity: p.entity, at: v.pos, vel: v.vel, dist, vehicle: p.vehicle })
        })
        .min_by(|a, b| a.dist.total_cmp(&b.dist))
}

/// Remember who it's looking at, and for how long.
pub(super) fn track(bot: &mut Bot, sighting: Option<&Sighting>) {
    bot.engaged = sighting.is_some();
    match sighting {
        Some(s) if bot.combat.target == Some(s.entity) => bot.combat.seen += 1,
        Some(s) => {
            bot.combat.target = Some(s.entity);
            bot.combat.seen = 0;
        }
        None => {
            bot.combat.target = None;
            bot.combat.seen = 0;
        }
    }
}

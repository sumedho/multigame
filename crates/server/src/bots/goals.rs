//! What a bot sets out to do: the point to go for, an errand first, a vehicle to take.

use super::*;

/// Where a bot is off to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Goal {
    /// A control point (index into `points()`).
    Point(usize),
    /// Somewhere to resupply: a crate, health pack, pouch or pad.
    Errand(Vec3),
    /// A place by someone it's with.
    Beside(Vec3),
}

impl Goal {
    pub(super) fn pos(self) -> Vec3 {
        match self {
            Goal::Point(i) => points()[i].pos,
            Goal::Errand(at) | Goal::Beside(at) => at,
        }
    }

    /// How near (across) counts as there.
    pub(super) fn radius(self) -> f32 {
        match self {
            Goal::Point(i) => points()[i].radius,
            Goal::Errand(_) | Goal::Beside(_) => 1.0,
        }
    }

    pub(super) fn point(self) -> Option<usize> {
        match self {
            Goal::Point(i) => Some(i),
            Goal::Errand(_) | Goal::Beside(_) => None,
        }
    }

    /// Whether someone with their feet at `feet` is there.
    pub(super) fn reached(self, feet: Vec3) -> bool {
        match self {
            Goal::Point(i) => in_zone(&points()[i], feet),
            Goal::Errand(at) | Goal::Beside(at) => (feet - at).with_y(0.0).length() < self.radius() && (at.y - 1.0..=at.y + 2.5).contains(&feet.y),
        }
    }
}

/// A little extra distance on points further from `team`'s base, so that of two points about as
/// far away, a bot picks the one nearer home. On a point-symmetric map a bot at the middle point
/// is exactly as far from both side points; picking the first in the list sent both teams to B,
/// so the B side saw twice the fighting of the D side. This way each team favours its own side.
pub(super) fn home_bias(i: usize, team: Team) -> f32 {
    points()[i].pos.distance(points()[home_point(team)].pos) * 0.05
}

/// Which point a squad (its team's number `squad`, about `pos`) should head for.
pub(super) fn objective(role: Role, team: Team, pos: Vec3, squad: u32, world: &Situation) -> usize {
    let defs = points();
    let dist = |i: usize| (defs[i].pos - pos).with_y(0.0).length() + home_bias(i, team);
    let mut targets: Vec<usize> = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] != Some(team) && defs[i].home != Some(team.other()))
        .collect();
    targets.sort_by(|&a, &b| dist(a).total_cmp(&dist(b)));
    let under_attack = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] == Some(team) && world.attacked[i] && defs[i].home.is_none())
        .min_by(|&a, &b| dist(a).total_cmp(&dist(b)));
    let enemy_base = defs[home_point(team.other())].pos;
    let frontline = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] == Some(team) && defs[i].home.is_none())
        .min_by(|&a, &b| defs[a].pos.distance(enemy_base).total_cmp(&defs[b].pos.distance(enemy_base)));
    let home = home_point(team);
    match role {
        Role::Assault => targets.first().copied().or(under_attack).or(frontline).unwrap_or(home),
        Role::Flank => {
            // The second-nearest; if the next ones are about as far (a symmetric map), spread the
            // flankers between them.
            let rest = targets.get(1..).unwrap_or(&[]);
            // Flankers go where the enemy isn't.
            let enemies_near = |i: usize| {
                world.players.iter().filter(|p| p.alive && p.team != team && p.body.distance(defs[i].pos) < 40.0).count()
            };
            let pick = match rest {
                [a, b, ..] if (dist(*a) - dist(*b)).abs() < 25.0 => {
                    let (ea, eb) = (enemies_near(*a), enemies_near(*b));
                    Some(if ea != eb {
                        if ea < eb { *a } else { *b }
                    } else if squad.is_multiple_of(2) {
                        *a
                    } else {
                        *b
                    })
                }
                [a, ..] => Some(*a),
                [] => None,
            };
            pick.or(targets.first().copied()).or(under_attack).or(frontline).unwrap_or(home)
        }
        Role::Defend => under_attack.or(frontline).or(targets.first().copied()).unwrap_or(home),
    }
}

/// Whether a squad's objective still needs doing: a point to take that we don't hold yet (attackers),
/// or one of ours (defenders).
pub(super) fn still_wanted(role: Role, team: Team, goal: usize, world: &Situation) -> bool {
    let p = points()[goal];
    match role {
        Role::Assault | Role::Flank => world.owner[goal] != Some(team) && p.home != Some(team.other()),
        Role::Defend => world.owner[goal] == Some(team) && p.home.is_none(),
    }
}

/// Where to go to resupply, if the bot needs to: low on ammo, the nearest crate its team holds
/// (or a pouch close by), staying until full; badly hurt, the nearest health pack. Bots don't
/// manage stairs on purpose, so only supplies on the ground.
pub(super) fn supply_errand(bot: &mut Bot, pos: Vec3, health: &Health, weapon: &Weapon, team: Team, class: Class, world: &Situation) -> Option<Vec3> {
    if !health.is_alive() {
        bot.resupplying = false;
        return None;
    }
    let want_ammo = if bot.resupplying { !weapon.is_full() } else { weapon.magazines_left() < 1.5 };
    // Medics heal themselves.
    let want_health = class != Class::Medic && health.hp < 45;
    let mut best: Option<(f32, Vec3)> = None;
    let mut consider = |at: Vec3, reach: f32| {
        let d = (at - pos).with_y(0.0).length();
        if d < reach && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, at));
        }
    };
    for (i, s) in supplies().iter().enumerate() {
        if s.pos.y > shared::terrain::height(s.pos.x, s.pos.z) + 1.0 {
            continue;
        }
        match s.kind {
            SupplyKind::Ammo if want_ammo && world.owner[s.point] == Some(team) => consider(s.pos, 90.0),
            kind if kind.is_medkit() && want_health && !world.supply.is_taken(i) => consider(s.pos, 50.0),
            _ => {}
        }
    }
    if want_ammo {
        for p in world.pouches {
            consider(*p, 30.0);
        }
    }
    bot.resupplying = want_ammo && best.is_some();
    best.map(|(_, at)| at)
}

/// A tank out of shells drives back to the nearest pad its team holds, and waits there until
/// it's full again.
pub(super) fn rearm_errand(bot: &mut Bot, team: Team, v: &VehicleInfo, world: &Situation) -> Option<Vec3> {
    let gun = v.kind.spec().gun.filter(|g| g.magazine > 0)?;
    bot.resupplying = if bot.resupplying { v.gun.ammo < gun.magazine } else { v.gun.ammo == 0 };
    if !bot.resupplying {
        return None;
    }
    let pad = supplies()
        .iter()
        .filter(|s| s.kind == SupplyKind::Pad && world.owner[s.point] == Some(team))
        .min_by(|a, b| a.pos.distance(v.pos).total_cmp(&b.pos.distance(v.pos)));
    bot.resupplying = pad.is_some();
    pad.map(|s| s.pos)
}

/// A free vehicle near a freshly spawned bot, for it to drive: the best one about, not just the
/// nearest (the Wasps park nearest the spawn, and the tank never got taken while one was left).
pub(super) fn pick_vehicle(pos: Vec3, team: Team, world: &Situation, claimed: &[Entity]) -> Option<Entity> {
    // How many metres further it's worth walking for each.
    let worth = |kind: Vehicle| match kind {
        Vehicle::Tank => 30.0,
        Vehicle::Gunship => 20.0,
        Vehicle::Buggy => 8.0,
        Vehicle::Bike => 0.0,
    };
    world
        .vehicles
        .iter()
        .filter(|v| {
            !v.driver
                && v.crew.is_none_or(|t| t == team)
                && v.hull > v.kind.max_health() / 2
                && !claimed.contains(&v.entity)
                && (v.pos - pos).with_y(0.0).length() < 40.0
        })
        .min_by(|a, b| (a.pos.distance(pos) - worth(a.kind)).total_cmp(&(b.pos.distance(pos) - worth(b.kind))))
        .map(|v| v.entity)
}

/// A friendly vehicle of these `kinds` on the ground within `reach` metres, with a driver (aboard,
/// or a bot on its way) and nobody at its weapon, or on the way to it.
pub(super) fn pick_gunner_seat(pos: Vec3, team: Team, world: &Situation, claimed: &[Entity], reach: f32, kinds: &[Vehicle]) -> Option<Entity> {
    world
        .vehicles
        .iter()
        .filter(|v| {
            v.gunner_wanted
                && kinds.contains(&v.kind)
                && !world.gunner_claims.contains(&v.entity)
                && (claimed.contains(&v.entity) || (v.driver && v.crew == Some(team)))
                && v.crew.is_none_or(|t| t == team)
                && v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT
                && (v.pos - pos).with_y(0.0).length() < reach
        })
        .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
        .map(|v| v.entity)
}

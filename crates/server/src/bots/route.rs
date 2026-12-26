//! Finding the way: flow fields to the control points, paths to anywhere else, and cover.

use super::*;

/// Where a bot on foot is heading.
#[derive(Clone, Copy)]
pub(super) enum Dest {
    /// A control point, by the plain way or the covered one (out of sight of it).
    Point(usize, bool),
    /// Anywhere else (a post, a crate, a pad).
    Spot(Vec3),
}

impl Dest {
    pub(super) fn pos(self) -> Vec3 {
        match self {
            Dest::Point(i, _) => points()[i].pos,
            Dest::Spot(at) => at,
        }
    }
}

/// How far there is to go to `dest` along the route it's following (straight there if it's off
/// the grid).
pub(super) fn distance_left(bot: &Bot, pos: Vec3, dest: Dest, world: &Situation) -> f32 {
    let straight = (dest.pos() - pos).with_y(0.0).length();
    match dest {
        Dest::Point(i, covered) => {
            let field = if covered { &world.fields.covered[i] } else { &world.fields.direct[i] };
            shared::nav::nav().node_at(pos).map(|n| field.dist[n as usize]).filter(|d| d.is_finite()).unwrap_or(straight)
        }
        Dest::Spot(_) => match bot.route.path.first() {
            Some((first, _)) => {
                first.distance(pos) + bot.route.path.windows(2).map(|w| w[0].0.distance(w[1].0)).sum::<f32>()
            }
            None => straight,
        },
    }
}

/// How long to wait after finding no way somewhere before looking again.
const RETRY_TICKS: u32 = 64;
/// The most places a search for a path looks at: enough to cross Atoll from end to end.
const SEARCH_BUDGET: usize = 60_000;

/// The next place to head for on the way to `dest`, and whether to jump to get there: along the
/// flow field to a control point, or along a path searched out to a spot (kept, and searched
/// again now and then or if it's lost). Straight there if it's off the grid.
pub(super) fn next_step(bot: &mut Bot, pos: Vec3, dest: Dest, world: &Situation) -> (Vec3, bool) {
    let nav = shared::nav::nav();
    match dest {
        Dest::Point(i, covered) => {
            let field = if covered { &world.fields.covered[i] } else { &world.fields.direct[i] };
            nav.waypoint(field, pos, 4).unwrap_or((points()[i].pos, false))
        }
        Dest::Spot(to) => {
            bot.route.age += 1;
            let route = &bot.route;
            // (No way found: try again in a second, not every tick. A search that fails looks at
            // everywhere there is, and a few bots at it took ten times as long as all the rest of
            // the server.)
            let done = route.path.is_empty() && (!route.failed || route.age > RETRY_TICKS);
            let stale = route.to.is_none_or(|t| t.distance(to) > 1.5) || route.age > 160 || done;
            if stale {
                bot.route.to = Some(to);
                bot.route.age = 0;
                let found = match (nav.node_at(pos), nav.node_at(to)) {
                    (Some(a), Some(b)) => nav.path(a, b, SEARCH_BUDGET),
                    _ => None,
                };
                bot.route.failed = found.is_none();
                bot.route.path = found.map_or_else(Vec::new, |p| {
                    p.windows(2).map(|w| (nav.nodes[w[1] as usize].pos, nav.is_jump(w[0], w[1]))).collect()
                });
            }
            // Drop the places already reached.
            while bot.route.path.first().is_some_and(|(p, _)| (p - pos).xz().length() < 0.9 && (p.y - pos.y).abs() < 1.0) {
                bot.route.path.remove(0);
            }
            // Aim a couple of places ahead, but not past a jump (go to the foot of it, then jump)
            // or a doorway (aim for it exactly, not cutting the corner).
            let narrow = |at: Vec3| nav.node_at(at).is_some_and(|n| nav.nodes[n as usize].narrow);
            match (0..bot.route.path.len().min(3)).find(|&k| bot.route.path[k].1 || narrow(bot.route.path[k].0)) {
                Some(k) if bot.route.path[k].1 && k > 0 => (bot.route.path[k - 1].0, false),
                Some(k) => bot.route.path[k],
                // (The furthest of those the straight way to is clear: no cutting corners.)
                None => (0..bot.route.path.len().min(3))
                    .rev()
                    .find(|&k| k == 0 || shared::nav::walk_clear(pos, bot.route.path[k].0))
                    .map_or((to, false), |k| bot.route.path[k]),
            }
        }
    }
}

/// Somewhere close by to fight `enemy` from (Killzone-style: candidates scored as a weighted sum):
/// cover from them that still lets us see them (+20), a good range for the weapon (+10), and not
/// far to get to. `None` if nothing nearby beats staying put.
pub(super) fn pick_cover(pos: Vec3, enemy_eye: Vec3, ideal_range: f32) -> Option<Vec3> {
    let nav = shared::nav::nav();
    let mut spots = shared::nav::cover().near(pos, 10.0);
    spots.sort_by(|a, b| nav.nodes[*a as usize].pos.distance(pos).total_cmp(&nav.nodes[*b as usize].pos.distance(pos)));
    spots
        .into_iter()
        .take(20)
        .filter_map(|i| {
            let spot = nav.nodes[i as usize].pos;
            if (spot.y - pos.y).abs() > 1.5 || !shared::nav::covered_from(spot, enemy_eye) {
                return None;
            }
            let range = spot.distance(enemy_eye);
            let score = 20.0 + if (range - ideal_range).abs() < ideal_range * 0.4 { 10.0 } else { 0.0 } - spot.distance(pos);
            Some((score, spot))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, spot)| spot)
}

/// Can you walk here (not deep water, or there's a bridge over it that's still standing)?
pub(super) fn nav_walkable(x: f32, z: f32, rubble: &Rubble) -> bool {
    let g = shared::terrain::grid();
    let Some(level) = g.water_level(x, z) else {
        return true;
    };
    if g.water_depth(x, z) <= shared::terrain::SWIM_DEPTH {
        return true;
    }
    shared::movement::solid_blocks(rubble).any(|b| {
        let a = b.aabb();
        b.palette == shared::level::PALETTE_FLOOR
            && x > a.min.x
            && x < a.max.x
            && z > a.min.z
            && z < a.max.z
            && a.max.y >= level
            && a.max.y < level + 3.0
    })
}

/// How long after a bridge deck goes the bots' new routes come into use. Working them out takes
/// a few hundred ms (many ticks), so it's done on another thread; they're picked up at a fixed
/// tick, not whenever they happen to be ready, so seeded matches (the balance tool) still replay
/// exactly.
pub(super) const REROUTE_TICKS: u32 = 128;

/// The flow fields to the control points, rebuilt when a bridge deck is destroyed (or comes back
/// for a new round): places on it are gone, and the way round goes another way.
#[derive(Default)]
pub(super) struct FieldsCache {
    /// The decks missing from `fields`.
    decks_gone: Vec<usize>,
    /// `None`: the intact level's.
    fields: Option<shared::nav::FieldSet>,
    pending: Option<PendingFields>,
}

struct PendingFields {
    decks_gone: Vec<usize>,
    ticks_left: u32,
    built: std::thread::JoinHandle<shared::nav::FieldSet>,
}

impl FieldsCache {
    /// The fields to use this tick. Call it once a tick.
    pub(super) fn get(&mut self, rubble: &Rubble) -> &shared::nav::FieldSet {
        let gone: Vec<usize> = shared::movement::level_blocks()
            .iter()
            .enumerate()
            .filter(|(i, b)| b.palette == shared::level::PALETTE_FLOOR && rubble.is_destroyed(*i))
            .map(|(i, _)| i)
            .collect();
        if gone.is_empty() {
            // Intact (perhaps a new round, making anything still being worked out useless).
            *self = Self::default();
            return shared::nav::fields();
        }
        if let Some(mut p) = self.pending.take() {
            p.ticks_left -= 1;
            if p.ticks_left == 0 {
                // (Only waits if the machine is so slow that it isn't done yet.)
                self.fields = Some(p.built.join().expect("working out the bots' routes panicked"));
                self.decks_gone = p.decks_gone;
            } else {
                self.pending = Some(p);
            }
        }
        // (More decks lost meanwhile are picked up by another go after this one.)
        if self.pending.is_none() && gone != self.decks_gone {
            let rubble = rubble.clone();
            self.pending = Some(PendingFields {
                decks_gone: gone,
                ticks_left: REROUTE_TICKS,
                built: std::thread::spawn(move || shared::nav::FieldSet::build(&rubble)),
            });
        }
        self.fields.as_ref().unwrap_or_else(|| shared::nav::fields())
    }
}

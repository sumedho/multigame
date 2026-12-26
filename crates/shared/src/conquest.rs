//! Conquest: two teams, five control points, tickets.
//!
//! - Each team has an uncapturable home base (A for Cobalt, E for Ember); B, C and D start neutral.
//! - Stand in a point's zone to move its capture towards your team; more teammates capture faster,
//!   and equal numbers of both teams freeze it (contested). An enemy point must first be
//!   neutralised, then captured.
//! - Every death costs your team a ticket. Hold most of the points that can be taken and the enemy
//!   bleeds tickets; hold them all and they bleed fast (see [`bleed_interval`]).
//!   A team at zero tickets loses; a new round starts shortly after.
//! - You respawn at a point your team holds.
//!
//! The rules here are pure functions so they're shared and easy to test; the server applies them.

use crate::level::Aabb;
use crate::movement::collides_with_level;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Teams
// ---------------------------------------------------------------------------------------------

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Reflect)]
pub enum Team {
    Cobalt,
    Ember,
}

impl Team {
    pub const BOTH: [Team; 2] = [Team::Cobalt, Team::Ember];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn other(self) -> Team {
        match self {
            Team::Cobalt => Team::Ember,
            Team::Ember => Team::Cobalt,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Team::Cobalt => "Cobalt",
            Team::Ember => "Ember",
        }
    }

    /// Which way this team pushes a point's capture value (Cobalt to -1, Ember to +1).
    pub fn sign(self) -> f32 {
        match self {
            Team::Cobalt => -1.0,
            Team::Ember => 1.0,
        }
    }

    pub fn color(self) -> Color {
        match self {
            Team::Cobalt => Color::srgb(0.25, 0.55, 1.0),
            Team::Ember => Color::srgb(1.0, 0.45, 0.15),
        }
    }

    /// A player's body colour: the team colour, varied a little per player.
    pub fn player_color(self, variant: u64) -> Color {
        let shade = (variant % 5) as f32 * 0.05;
        match self {
            Team::Cobalt => Color::srgb(0.15 + shade, 0.35 + shade, 0.85),
            Team::Ember => Color::srgb(1.0, 0.5 + shade, 0.18 + shade),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Control points
// ---------------------------------------------------------------------------------------------

/// A control point's fixed layout. The zone is a vertical cylinder.
#[derive(Clone, Copy, Debug)]
pub struct PointDef {
    pub name: char,
    /// Centre of the zone, at ground level.
    pub pos: Vec3,
    pub radius: f32,
    /// How far above `pos` the zone reaches (so standing on a bunker or tower roof counts).
    pub height: f32,
    /// Home bases can't be captured and are always spawnable for their team.
    pub home: Option<Team>,
    /// Where the flag stands, above `pos` (e.g. on the tower's roof).
    pub flag_height: f32,
}

pub const POINT_COUNT: usize = 5;

/// The map's control points, in order A..E, with their centres on the ground.
pub fn points() -> [PointDef; POINT_COUNT] {
    use std::sync::OnceLock;
    static POINTS: OnceLock<[PointDef; POINT_COUNT]> = OnceLock::new();
    *POINTS.get_or_init(|| points_in(crate::map::map(), crate::terrain::grid()))
}

/// The control points of any map (on its terrain).
pub fn points_in(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> [PointDef; POINT_COUNT] {
    let defs: Vec<PointDef> = m
        .points
        .iter()
        .map(|p| PointDef {
            name: p.name,
            pos: Vec3::new(p.x, grid.height(p.x, p.z), p.z),
            radius: p.radius,
            height: p.height,
            home: p.home,
            flag_height: p.flag_height,
        })
        .collect();
    defs.try_into().expect("the map must have exactly 5 control points")
}

pub fn home_point(team: Team) -> usize {
    points().iter().position(|p| p.home == Some(team)).expect("each team needs a home base")
}

/// Replicated; identifies which of [`points`] this entity is.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ControlPoint(pub u8);

impl ControlPoint {
    pub fn def(self) -> PointDef {
        points()[self.0 as usize]
    }
}

/// Replicated capture state.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PointState {
    pub owner: Option<Team>,
    /// -1 = fully Cobalt, +1 = fully Ember, 0 = neutral.
    pub capture: f32,
    /// Both teams present in equal numbers.
    pub contested: bool,
    /// The owner's enemies are in the zone. Nobody can spawn at an attacked point.
    pub attacked: bool,
}

impl PointState {
    pub fn initial(def: &PointDef) -> Self {
        let capture = def.home.map_or(0.0, |t| t.sign());
        Self { owner: def.home, capture, contested: false, attacked: false }
    }
}

pub fn in_zone(def: &PointDef, feet: Vec3) -> bool {
    let d = (feet - def.pos).with_y(0.0).length();
    d < def.radius && feet.y >= def.pos.y - 1.0 && feet.y <= def.pos.y + def.height
}

/// Seconds for one player to capture a neutral point (twice as long from enemy-held).
pub const CAPTURE_SECS: f32 = 6.0;

/// You can't spawn at a point (other than your base) with an enemy this close to it
/// (horizontally), even outside its zone: someone waiting just outside it, behind cover, would
/// otherwise catch people as they appear.
pub const SPAWN_CLEAR_RADIUS: f32 = 40.0;

/// Who can spawn at each point: its owner, unless enemies are in the zone. A base is always open
/// to its team.
pub fn spawnable<'a>(points: impl IntoIterator<Item = (&'a ControlPoint, &'a PointState)>) -> [Option<Team>; POINT_COUNT] {
    let mut out = [None; POINT_COUNT];
    for (cp, state) in points {
        let home = cp.def().home.is_some();
        out[cp.0 as usize] = state.owner.filter(|_| home || !state.attacked);
    }
    out
}

/// Whether `team` can spawn at point `i`: it's theirs and not under attack (see [`spawnable`]),
/// with no living enemy within [`SPAWN_CLEAR_RADIUS`] of it (except a base).
pub fn can_spawn_at(i: usize, team: Team, spawnable: &[Option<Team>; POINT_COUNT], enemies: &[Vec3]) -> bool {
    let def = points()[i];
    spawnable[i] == Some(team)
        && (def.home.is_some() || !enemies.iter().any(|e| (*e - def.pos).with_y(0.0).length() < SPAWN_CLEAR_RADIUS))
}

/// The point to respawn at. `choice` 1..=5 picks one; if it isn't open ([`can_spawn_at`]), the
/// nearest one that is; with no choice (0), the base. The server spawns people with this and the
/// death screen shows what it gives.
pub fn spawn_point(team: Team, choice: u8, spawnable: &[Option<Team>; POINT_COUNT], enemies: &[Vec3]) -> usize {
    let defs = points();
    let ok = |i: usize| can_spawn_at(i, team, spawnable, enemies);
    match (choice as usize).checked_sub(1).filter(|&i| i < POINT_COUNT) {
        Some(i) if ok(i) => i,
        Some(i) => (0..POINT_COUNT)
            .filter(|&j| ok(j))
            .min_by(|&a, &b| defs[a].pos.distance(defs[i].pos).total_cmp(&defs[b].pos.distance(defs[i].pos)))
            .unwrap_or(home_point(team)),
        None => home_point(team),
    }
}
/// Extra attackers beyond this don't speed it up further.
pub const MAX_CAPTURE_MULTIPLIER: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureChange {
    /// The previous owner lost it; it's neutral now.
    Neutralized { lost_by: Team },
    Captured { by: Team },
}

/// Advance a point by one tick, given how many living players of each team are in its zone.
pub fn step_capture(def: &PointDef, state: &mut PointState, present: [u32; 2], dt: f32) -> Option<CaptureChange> {
    let (cobalt, ember) = (present[0], present[1]);
    state.contested = cobalt > 0 && cobalt == ember;
    state.attacked = state.owner.is_some_and(|owner| present[owner.other().index()] > 0);
    if def.home.is_some() || cobalt == ember {
        return None;
    }
    let (team, lead) = if cobalt > ember { (Team::Cobalt, cobalt - ember) } else { (Team::Ember, ember - cobalt) };
    let rate = lead.min(MAX_CAPTURE_MULTIPLIER) as f32 / CAPTURE_SECS;
    let before = state.capture;
    state.capture = (state.capture + team.sign() * rate * dt).clamp(-1.0, 1.0);

    // Crossing the middle: the old owner loses it.
    if let Some(owner) = state.owner
        && owner != team
        && before * state.capture <= 0.0
    {
        state.owner = None;
        return Some(CaptureChange::Neutralized { lost_by: owner });
    }
    if state.owner.is_none() && state.capture * team.sign() >= 1.0 {
        state.owner = Some(team);
        return Some(CaptureChange::Captured { by: team });
    }
    None
}

/// Somewhere to spawn at a point: one of a ring of spots around its centre that's clear of the
/// level. `seed` picks which (spread players out).
pub fn spawn_spot(def: &PointDef, seed: u64) -> Vec3 {
    spawn_spot_safe(def, seed, &[])
}

/// A spawn spot at a point, as safe as possible from `enemies` (their feet positions): out of
/// sight of any within 90 m, and otherwise as far from them as it can be. Ties go by `seed`.
pub fn spawn_spot_safe(def: &PointDef, seed: u64, enemies: &[Vec3]) -> Vec3 {
    let danger = |p: Vec3| -> f32 {
        let body = p + Vec3::Y * 1.1;
        enemies
            .iter()
            .filter(|e| e.distance(p) < 90.0)
            .map(|e| {
                let seen = crate::weapon::level_hit(*e + Vec3::Y * crate::movement::EYE_HEIGHT, body, &crate::level::NO_RUBBLE).is_none();
                // Being seen dominates; nearer is worse either way.
                (if seen { 100.0 } else { 0.0 }) + 10.0 * (1.0 - e.distance(p) / 90.0)
            })
            .sum()
    };
    let candidates = spawn_spots(def, seed);
    candidates
        .iter()
        .copied()
        .min_by(|a, b| danger(*a).total_cmp(&danger(*b)))
        .unwrap_or(def.pos + Vec3::Y * 0.01)
}

/// The usable spawn spots at a point, starting at one picked by `seed`.
fn spawn_spots(def: &PointDef, seed: u64) -> Vec<Vec3> {
    const SPOTS: usize = 12;
    // Bases are big and safe: spread out around them, clear of the flag. Elsewhere, spawn inside
    // the zone (holding it).
    let ring = if def.home.is_some() { def.radius + 4.0 + (seed % 5) as f32 } else { (def.radius - 2.0).max(1.5) };
    // Ember's base is Cobalt's turned half round or in a mirror, whichever the map is, and so is
    // its ring: the same seed puts both teams in matching spots. (When it was always turned, the
    // first driver of a round was by the gunship on one side of Atoll and by the tank on the other.)
    let ember = def.home == Some(Team::Ember);
    let (flip_x, flip_z) = match crate::map::map().terrain.symmetry {
        _ if !ember => (1.0, 1.0),
        crate::map::Symmetry::MirrorX => (-1.0, 1.0),
        crate::map::Symmetry::Point | crate::map::Symmetry::None => (-1.0, -1.0),
    };
    (0..SPOTS)
        .map(|i| {
            let k = (i + seed as usize) % SPOTS;
            let angle = k as f32 / SPOTS as f32 * core::f32::consts::TAU;
            let p = def.pos + Vec3::new(angle.cos() * flip_x, 0.0, angle.sin() * flip_z) * ring;
            p.with_y(crate::terrain::height_at(p))
        })
        // Not in a block, and not in the water.
        .filter(|p| !collides_with_level(*p, &crate::level::NO_RUBBLE) && crate::terrain::water_level(p.x, p.z).is_none())
        .collect()
}

/// Whether a block would sit on or crowd a control point or vehicle spawn (the level generator
/// keeps these clear).
pub fn near_objective(aabb: &Aabb) -> bool {
    near_objective_in(crate::map::map(), crate::terrain::grid(), aabb)
}

pub fn near_objective_in(m: &crate::map::MapDef, grid: &crate::terrain::Grid, aabb: &Aabb) -> bool {
    let near = |p: Vec3, r: f32| {
        let closest = p.clamp(aabb.min, aabb.max);
        (closest - p).with_y(0.0).length() < r
    };
    points_in(m, grid).iter().any(|d| d.home.is_some() && near(d.pos, d.radius + 2.0))
        || crate::vehicle::vehicle_spawns_in(m, grid).iter().any(|(kind, p, _)| near(*p, kind.half().max_element() + 2.0))
}

// ---------------------------------------------------------------------------------------------
// Tickets and the round
// ---------------------------------------------------------------------------------------------

pub const DEFAULT_TICKETS: u16 = 150;
/// How often a team bleeds a ticket while the enemy holds most of the points that can be taken
/// (two of three on Highlands), and while the enemy holds all of them.
pub const BLEED_MAJORITY_SECS: f32 = 3.5;
pub const BLEED_ALL_SECS: f32 = 1.0;
/// Pause between rounds: long enough for the loser's flagship to come down and the results to be
/// read.
pub const ROUND_RESTART_SECS: f32 = 18.0;
/// A round's last push starts when a team is down to this share of its tickets.
pub const LAST_PUSH: f32 = 0.2;

/// Replicated singleton.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MatchState {
    pub tickets: [u16; 2],
    /// What each team started the round with.
    pub full: u16,
    /// Set when the round is over.
    pub winner: Option<Team>,
    /// Ticks until the next round starts (while `winner` is set).
    pub restart_in: u16,
}

impl MatchState {
    pub fn new(tickets: u16) -> Self {
        Self { tickets: [tickets; 2], full: tickets, winner: None, restart_in: 0 }
    }

    pub fn live(&self) -> bool {
        self.winner.is_none()
    }

    /// The share of its tickets a team has left (0..1).
    pub fn left(&self, team: Team) -> f32 {
        (self.tickets[team.index()] as f32 / self.full.max(1) as f32).min(1.0)
    }

    /// How near the end is: 0 as the round starts, 1 when somebody's out of tickets.
    pub fn tension(&self) -> f32 {
        1.0 - self.left(Team::Cobalt).min(self.left(Team::Ember))
    }

    /// Somebody's nearly out of tickets (and the round's still on).
    pub fn last_push(&self) -> bool {
        self.live() && self.tension() >= 1.0 - LAST_PUSH
    }

    /// Take tickets from a team; returns true if that ended the round.
    pub fn lose_tickets(&mut self, team: Team, n: u16) -> bool {
        if !self.live() {
            return false;
        }
        let t = &mut self.tickets[team.index()];
        *t = t.saturating_sub(n);
        if *t == 0 {
            self.winner = Some(team.other());
            self.restart_in = (ROUND_RESTART_SECS * crate::FIXED_TIMESTEP_HZ as f32) as u16;
            return true;
        }
        false
    }
}

/// How often (seconds) each team loses a ticket to the bleed, from how many of the `contested`
/// points (the ones that can be taken: not the bases) each holds. `None`: not bleeding. A team
/// bleeds while the other holds most of them (more than half, and more than it does), and fast
/// while the other holds every one. A narrow lead in a tug of war costs little; dominating ends the
/// round. (The old rule, "fewer points bleeds the difference every 5 s", let 2-1 swings cancel out:
/// most rounds ran out the clock.)
pub fn bleed_interval(owned: [u32; 2], contested: u32) -> [Option<f32>; 2] {
    let rate = |mine: u32, theirs: u32| {
        if theirs == contested && mine == 0 {
            Some(BLEED_ALL_SECS)
        } else if theirs > mine && theirs * 2 > contested {
            Some(BLEED_MAJORITY_SECS)
        } else {
            None
        }
    };
    [rate(owned[0], owned[1]), rate(owned[1], owned[0])]
}

/// The team with fewer players (Cobalt on a tie).
pub fn smaller_team(counts: [u32; 2]) -> Team {
    if counts[1] < counts[0] { Team::Ember } else { Team::Cobalt }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spawn_point_you_cant_have_falls_back_to_the_nearest_open_one() {
        let defs = points();
        let team = Team::Cobalt;
        let mut states = defs.map(|d| PointState { owner: Some(team), ..PointState::initial(&d) });
        let open = |states: &[PointState; POINT_COUNT]| {
            let cps: Vec<ControlPoint> = (0..POINT_COUNT as u8).map(ControlPoint).collect();
            spawnable(cps.iter().zip(states))
        };
        let picked = (0..POINT_COUNT).find(|&i| defs[i].home.is_none()).unwrap();
        let choice = picked as u8 + 1;
        assert_eq!(spawn_point(team, choice, &open(&states), &[]), picked);
        assert_eq!(spawn_point(team, 0, &open(&states), &[]), home_point(team), "no choice: the base");
        // An enemy lurking near it, or someone attacking it: somewhere else that's open.
        let lurker = defs[picked].pos + Vec3::X * (SPAWN_CLEAR_RADIUS - 1.0);
        let other = spawn_point(team, choice, &open(&states), &[lurker]);
        assert!(other != picked && can_spawn_at(other, team, &open(&states), &[lurker]));
        states[picked].attacked = true;
        assert_ne!(spawn_point(team, choice, &open(&states), &[]), picked);
        // Nothing else left: the base, even with enemies in it.
        let home = home_point(team);
        for (i, s) in states.iter_mut().enumerate() {
            s.owner = (i == home).then_some(team);
            s.attacked = true;
        }
        assert_eq!(spawn_point(team, choice, &open(&states), &[defs[home].pos]), home);
    }

    const DT: f32 = 1.0 / 64.0;

    fn run(def: &PointDef, state: &mut PointState, present: [u32; 2], secs: f32) -> Vec<CaptureChange> {
        (0..(secs / DT).round() as usize).filter_map(|_| step_capture(def, state, present, DT)).collect()
    }

    #[test]
    fn one_player_captures_a_neutral_point_in_capture_secs() {
        let def = points()[2];
        let mut s = PointState::initial(&def);
        assert!(run(&def, &mut s, [0, 1], CAPTURE_SECS - 0.1).is_empty());
        assert_eq!(run(&def, &mut s, [0, 1], 0.2), vec![CaptureChange::Captured { by: Team::Ember }]);
        assert_eq!(s.owner, Some(Team::Ember));
    }

    #[test]
    fn enemy_points_are_neutralised_then_captured_faster_with_more_players() {
        let def = points()[1];
        let mut s = PointState { owner: Some(Team::Ember), capture: 1.0, contested: false, attacked: false };
        // Three Cobalt: 3x speed, so neutral after CAPTURE_SECS / 3, captured after twice that.
        let changes = run(&def, &mut s, [3, 0], CAPTURE_SECS * 2.0 / 3.0 + 0.05);
        assert_eq!(
            changes,
            vec![CaptureChange::Neutralized { lost_by: Team::Ember }, CaptureChange::Captured { by: Team::Cobalt }]
        );
    }

    #[test]
    fn equal_numbers_contest() {
        let def = points()[2];
        let mut s = PointState::initial(&def);
        run(&def, &mut s, [2, 2], 10.0);
        assert_eq!(s.capture, 0.0);
        assert!(s.contested);
    }

    #[test]
    fn home_bases_cant_be_captured() {
        let def = points()[0];
        let mut s = PointState::initial(&def);
        assert!(run(&def, &mut s, [0, 5], 30.0).is_empty());
        assert_eq!(s.owner, Some(Team::Cobalt));
    }

    #[test]
    fn bleeding_and_round_end() {
        assert_eq!(bleed_interval([0, 3], 3), [Some(BLEED_ALL_SECS), None]);
        assert_eq!(bleed_interval([1, 2], 3), [Some(BLEED_MAJORITY_SECS), None]);
        assert_eq!(bleed_interval([2, 0], 3), [None, Some(BLEED_MAJORITY_SECS)]);
        assert_eq!(bleed_interval([1, 1], 3), [None, None]);
        assert_eq!(bleed_interval([0, 1], 3), [None, None], "one of three isn't a majority");
        let mut m = MatchState::new(100);
        assert_eq!((m.tension(), m.last_push()), (0.0, false));
        m.lose_tickets(Team::Ember, 79);
        assert!(!m.last_push());
        m.lose_tickets(Team::Ember, 1);
        assert!(m.last_push() && (m.tension() - 0.8).abs() < 1e-6);
        m.lose_tickets(Team::Ember, 20);
        assert!(!m.last_push() && m.tension() == 1.0, "it's over");

        let mut m = MatchState::new(3);
        assert!(!m.lose_tickets(Team::Cobalt, 2));
        assert!(m.lose_tickets(Team::Cobalt, 2));
        assert_eq!(m.winner, Some(Team::Ember));
        assert!(!m.lose_tickets(Team::Ember, 5), "no more losses once it's over");
    }

    #[test]
    fn the_map_is_sane() {
        let defs = points();
        assert_eq!(defs.iter().filter(|p| p.home.is_some()).count(), 2);
        // Bases are far apart, so vehicles matter.
        assert!(defs[home_point(Team::Cobalt)].pos.distance(defs[home_point(Team::Ember)].pos) > 250.0);
        // Objectives are flat.
        for p in defs {
            for (dx, dz) in [(p.radius, 0.0), (-p.radius, 0.0), (0.0, p.radius), (0.0, -p.radius)] {
                let h = crate::terrain::height(p.pos.x + dx, p.pos.z + dz);
                assert!((h - p.pos.y).abs() < 0.5, "{} isn't flat: {h} vs {}", p.name, p.pos.y);
            }
        }
        // The test range is empty.
        let tr = crate::map::test_range();
        assert!(crate::movement::level_blocks().iter().all(|b| (b.center - tr).with_y(0.0).length() > 30.0));
    }

    #[test]
    fn spawn_spots_are_clear() {
        for def in points() {
            for seed in 0..12 {
                assert!(!collides_with_level(spawn_spot(&def, seed), &crate::level::NO_RUBBLE), "{} {seed}", def.name);
            }
        }
    }

    /// (The other maps' tests check theirs, which are mirrored rather than turned.)
    #[test]
    fn both_teams_start_in_matching_spots() {
        let [cobalt, ember] = [Team::Cobalt, Team::Ember].map(|t| points()[home_point(t)]);
        for seed in 0..12 {
            let (a, b) = (spawn_spot(&cobalt, seed), spawn_spot(&ember, seed));
            assert!(Vec3::new(-a.x, a.y, -a.z).distance(b) < 0.3, "seed {seed}: {a} and {b}");
        }
    }

    #[test]
    fn spawns_avoid_the_enemy() {
        let b = points()[1];
        let enemy = b.pos + Vec3::new(35.0, 0.0, 0.0);
        let enemy = enemy.with_y(crate::terrain::height_at(enemy));
        for seed in 0..12 {
            let spot = spawn_spot_safe(&b, seed, &[enemy]);
            // On the far side of the point from them.
            assert!(spot.x < b.pos.x, "seed {seed}: spawned at {spot}, enemy at {enemy}");
        }
    }
}

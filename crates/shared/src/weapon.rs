//! Weapons: fire rate, ammo and reload rules, projectile ballistics, splash damage and hitboxes.
//!
//! Everything is data: a [`WeaponKind`] has a [`WeaponSpec`] (handling) that fires a [`ShotKind`]
//! with a [`ShotSpec`] (ballistics and damage). Vehicle guns use shot kinds too.
//!
//! Firing is predicted (the client runs `step_weapon` too, so shots leave instantly), but whether
//! a projectile hits anyone is decided only by the server.

use crate::level::Aabb;
use crate::movement::{DT, EYE_HEIGHT};
use crate::protocol::{Look, PlayerInput, Weapon};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

pub const MAX_HEALTH: u16 = 100;
/// 3 seconds.
pub const RESPAWN_TICKS: u16 = 192;

// ---------------------------------------------------------------------------------------------
// Specs
// ---------------------------------------------------------------------------------------------

/// A hand-held weapon.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum WeaponKind {
    /// Assault: all-rounder.
    #[default]
    Rifle,
    /// Engineer and medic: lighter, faster-firing, less damage.
    Carbine,
    /// Recon: slow, hard-hitting, one-shot headshots.
    Marksman,
    /// Engineer's second weapon: a rocket you steer with your aim while you hold the trigger.
    Launcher,
    /// Recon's second weapon: a submachine gun for close quarters. Very fast, but its rounds lose
    /// their punch with distance and fizzle out at about 40 m.
    Smg,
    /// Assault's second weapon: lobs a grenade in an arc that bursts on impact (see
    /// `ShotKind::Grenade`).
    GrenadeLauncher,
}

pub struct WeaponSpec {
    pub name: &'static str,
    /// Ticks between shots.
    pub fire_interval: u16,
    pub magazine: u16,
    /// Spare magazines you spawn with (and the most you can carry).
    pub spare: u16,
    pub reload_ticks: u16,
    pub shot: ShotKind,
}

impl WeaponKind {
    pub fn spec(self) -> WeaponSpec {
        let mut spec = match self {
            // ~9.1 shots/s, 1.75s reload. 9 body hits (~0.9s) to kill.
            WeaponKind::Rifle => WeaponSpec { name: "Plasma rifle", fire_interval: 7, magazine: 30, spare: 4, reload_ticks: 112, shot: ShotKind::Rifle },
            // ~10.7 shots/s, 1.5s reload. 10 body hits (~0.85s) to kill, but less reach.
            WeaponKind::Carbine => WeaponSpec { name: "Carbine", fire_interval: 6, magazine: 24, spare: 4, reload_ticks: 96, shot: ShotKind::Carbine },
            // 2 shots/s, 2.3s reload: three body hits in 1 s. A fifth spare magazine: a sniper
            // running dry is no fun.
            WeaponKind::Marksman => WeaponSpec { name: "Marksman rifle", fire_interval: 32, magazine: 6, spare: 5, reload_ticks: 150, shot: ShotKind::Marksman },
            // One rocket loaded, three spare; 2.7s to reload.
            WeaponKind::Launcher => WeaponSpec { name: "Guided launcher", fire_interval: 64, magazine: 1, spare: 3, reload_ticks: 172, shot: ShotKind::Rocket },
            // 16 shots/s, 1.5s reload; a magazine lasts 2 s. See `ShotKind::Smg` for its range.
            WeaponKind::Smg => WeaponSpec { name: "SMG", fire_interval: 4, magazine: 32, spare: 4, reload_ticks: 96, shot: ShotKind::Smg },
            // Single shot, 1.5 s to reload: six grenades, one every couple of seconds at best.
            WeaponKind::GrenadeLauncher => WeaponSpec {
                name: "Grenade launcher",
                fire_interval: 48,
                magazine: 1,
                spare: 5,
                reload_ticks: 96,
                shot: ShotKind::Grenade,
            },
        };
        crate::tuning::weapon(self, &mut spec);
        spec
    }
}

/// What a projectile is. Sent to clients so they can draw it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
pub enum ShotKind {
    #[default]
    Rifle,
    Carbine,
    Marksman,
    /// Tank main gun.
    Shell,
    /// Gunship nose gun.
    Autocannon,
    /// The engineer's guided rocket.
    Rocket,
    /// The Wasp's rapid-fire gun.
    Pulse,
    /// The recon's SMG.
    Smg,
    /// The engineer's launcher fired with a lock on an aircraft: a homing missile (see
    /// `crate::lockon`).
    Missile,
    /// The assault's launched grenade.
    Grenade,
    /// The tank's coaxial machine gun.
    Coax,
    /// The gunship's wing missiles, fired and steered by the gunner in the front seat.
    WingMissile,
    /// The buggy's deck gun.
    Mounted,
}

#[derive(Clone, Copy, Debug)]
pub struct ShotSpec {
    pub speed: f32,
    pub gravity: f32,
    pub lifetime_ticks: u16,
    /// Direct hit on a player's body or head.
    pub body_damage: u16,
    pub head_damage: u16,
    /// Direct hit on a vehicle.
    pub vehicle_damage: u16,
    /// Explosion on impact (0 = none): damage at the centre, falling off to 0 at the radius.
    pub splash_radius: f32,
    pub splash_damage: u16,
    /// How hard the blast shoves people (m/s at the centre); vehicles get a matching impulse.
    pub push: f32,
    /// Blast damage to destructible blocks at the centre (they have `level::TOUGHNESS`).
    pub wreck: u16,
    /// Damage falloff with distance flown: full damage up to `.0` metres, falling evenly to
    /// `.2` of it at `.1` metres and beyond. `(0, 0, 1)` for none. See [`ShotSpec::damage_at`].
    pub falloff: (f32, f32, f32),
    /// It only goes off once it's flown this far (0: always). Before that it's a dud: a direct
    /// hit does [`DUD_DAMAGE`], and there's no explosion.
    pub arm_distance: f32,
}

/// What an unarmed grenade does if it hits someone (it's a lump of metal moving fast).
pub const DUD_DAMAGE: u16 = 35;

impl ShotSpec {
    /// `damage` (one of this shot's damages) after flying `distance` metres.
    pub fn damage_at(&self, damage: u16, distance: f32) -> u16 {
        let (full, end, least) = self.falloff;
        if end <= full || distance <= full {
            return damage;
        }
        let k = ((distance - full) / (end - full)).min(1.0);
        ((damage as f32 * (1.0 - k * (1.0 - least))).round() as u16).max(1)
    }

    /// How far a shot of this kind flies before it's gone (ignoring drop).
    pub fn reach(&self) -> f32 {
        self.speed * self.lifetime_ticks as f32 * DT
    }
}

impl ShotKind {
    pub fn spec(self) -> ShotSpec {
        let bullet = |speed, body, head, vehicle| ShotSpec {
            speed,
            gravity: 5.0,
            lifetime_ticks: 96,
            body_damage: body,
            head_damage: head,
            vehicle_damage: vehicle,
            splash_radius: 0.0,
            splash_damage: 0,
            push: 0.0,
            wreck: 0,
            falloff: (0.0, 0.0, 1.0),
            arm_distance: 0.0,
        };
        let mut spec = match self {
            // Fast enough that you lead a runner by a body's width at 50 m, not three (they were
            // half this speed, and people, unlike bots, couldn't hit anything that moved). The
            // reach is what it was: about 300 m for the rifle, 210 m for the carbine.
            ShotKind::Rifle => ShotSpec { lifetime_ticks: 64, ..bullet(PROJECTILE_SPEED, BODY_DAMAGE, HEAD_DAMAGE, BODY_DAMAGE) },
            // Full damage to 25 m, fading to 60% by 55 m: up close it out-shoots the rifle (10 hits
            // in 0.84 s against 9 in 0.88 s), so the rifle has to be the better gun further out.
            // (Without this the carbine classes had the best kill/death ratios on every map.)
            ShotKind::Carbine => ShotSpec { lifetime_ticks: 52, falloff: (25.0, 55.0, 0.6), ..bullet(260.0, 10, 24, 10) },
            // Three body shots, or one to the head.
            ShotKind::Marksman => ShotSpec { gravity: 2.0, lifetime_ticks: 80, ..bullet(520.0, 45, 120, 30) },
            ShotKind::Shell => ShotSpec {
                // Faster than it was (90 m/s), with the drop scaled to match (speed squared over
                // gravity is the same), so it flies the same arc and reaches as far: it just
                // gets there sooner, before someone on foot has run out from under it.
                speed: 130.0,
                gravity: 18.8,
                // Long enough to come back down when lobbed at the gun's highest elevation.
                lifetime_ticks: 16 * 64,
                body_damage: 150,
                head_damage: 150,
                vehicle_damage: 280,
                // Kills within 3 m (measured to the chest: about 2.8 m from where it lands at
                // someone's feet), half a health bar at 4.5 m.
                splash_radius: 6.0,
                splash_damage: 200,
                push: 14.0,
                // Knocks a hole a piece or two wide in a wall.
                wreck: 130,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 0.0,
            },
            ShotKind::Autocannon => ShotSpec {
                speed: 220.0,
                gravity: 3.0,
                lifetime_ticks: 96,
                // Strong against vehicles; against infantry about a rifle's worth per hit plus a
                // little splash (playtests had the gunship dominating otherwise).
                body_damage: 18,
                head_damage: 30,
                vehicle_damage: 40,
                splash_radius: 2.5,
                splash_damage: 15,
                push: 1.5,
                // Chews through cover, slowly.
                wreck: 6,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 0.0,
            },
            // Fast and hard-hitting at close range: eight body hits kill, and it chews up light
            // vehicles (a buggy in about 18 hits). Explosive rounds: a small splash, so near
            // misses still hurt.
            ShotKind::Pulse => ShotSpec {
                gravity: 2.0,
                lifetime_ticks: 64,
                splash_radius: 1.8,
                splash_damage: 9,
                push: 0.6,
                wreck: 4,
                ..bullet(210.0, 13, 28, 22)
            },
            // Close quarters only: 12 hits kill up close (0.7 s, faster than the rifle), but past
            // 12 m it fades to a third of that by 32 m (so 25+ hits), and it's gone at ~40 m.
            ShotKind::Smg => ShotSpec { lifetime_ticks: 12, falloff: (12.0, 32.0, 0.35), ..bullet(220.0, 9, 20, 4) },
            // A rifle's punch, a bit faster and further: it's bolted to a tank.
            ShotKind::Coax => ShotSpec { lifetime_ticks: 112, ..bullet(190.0, 12, 28, 5) },
            // The same against people, and some use against light vehicles.
            ShotKind::Mounted => ShotSpec { lifetime_ticks: 112, ..bullet(190.0, 12, 28, 9) },
            // Fast and homing, but it takes three to bring a gunship down (two engineers, or one
            // that keeps at it): an answer to aircraft, not an instant kill.
            ShotKind::Missile => ShotSpec {
                speed: 90.0,
                gravity: 3.0,
                lifetime_ticks: 288,
                body_damage: 60,
                head_damage: 60,
                vehicle_damage: 180,
                splash_radius: 3.0,
                splash_damage: 40,
                push: 4.0,
                wreck: 20,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 0.0,
            },
            // The gunship's: steered like the engineer's rocket, a little faster, and lighter (a
            // buggy in two, the tank in five), since there are six on the racks and they come
            // from above.
            ShotKind::WingMissile => ShotSpec {
                speed: 75.0,
                gravity: 1.5,
                lifetime_ticks: 6 * 64,
                body_damage: 120,
                head_damage: 120,
                vehicle_damage: 300,
                splash_radius: 3.5,
                splash_damage: 70,
                push: 8.0,
                wreck: 80,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 0.0,
            },
            // Slow enough to steer (and to dodge); a buggy in one, the gunship in two, the tank
            // in four.
            ShotKind::Rocket => ShotSpec {
                speed: ROCKET_SPEED,
                gravity: 1.5,
                lifetime_ticks: 6 * 64,
                body_damage: 140,
                head_damage: 140,
                vehicle_damage: 420,
                splash_radius: 4.5,
                splash_damage: 90,
                push: 10.0,
                wreck: 120,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 0.0,
            },
            // A fixed, fairly slow muzzle velocity and real drop, and nothing random: the arc is
            // always the same, so it can be learned (the sight's range marks help: see
            // `GRENADE_SIGHT_RANGES`). It reaches ~160 m at most. A direct hit kills; one at
            // their feet nearly does (~80), a couple of metres off hurts (~35), and nothing past
            // 4.5 m. It arms after 12 m,
            // like a real 40 mm round, so it's no use point blank (and can't kill you with it).
            ShotKind::Grenade => ShotSpec {
                speed: GRENADE_SPEED,
                gravity: GRENADE_GRAVITY,
                lifetime_ticks: 5 * 64,
                body_damage: 100,
                head_damage: 100,
                vehicle_damage: 110,
                splash_radius: 4.5,
                splash_damage: 100,
                push: 7.0,
                // Two make a hole in a wall.
                wreck: 55,
                falloff: (0.0, 0.0, 1.0),
                arm_distance: 12.0,
            },
        };
        crate::tuning::shot(self, &mut spec);
        spec
    }
}

// Rifle numbers, which the tests and the original HUD use.
/// The plasma rifle's damage. Time to kill is a bit under a second: long enough to react, take
/// cover or get healed.
pub const BODY_DAMAGE: u16 = 12;
pub const HEAD_DAMAGE: u16 = 30;
pub const PROJECTILE_SPEED: f32 = 300.0;

impl WeaponSpec {
    /// The most spare rounds you can carry.
    pub fn max_reserve(&self) -> u16 {
        self.magazine * self.spare
    }
}

impl Weapon {
    /// A loaded weapon with a full set of spare magazines.
    pub fn new(kind: WeaponKind) -> Self {
        let spec = kind.spec();
        Self { kind, cooldown: 0, ammo: spec.magazine, reserve: spec.max_reserve(), reload: 0 }
    }

    pub fn is_reloading(&self) -> bool {
        self.reload > 0
    }

    /// Carrying as many spare rounds as you can.
    pub fn is_full(&self) -> bool {
        self.reserve >= self.kind.spec().max_reserve()
    }

    /// Nothing left at all.
    pub fn is_dry(&self) -> bool {
        self.ammo == 0 && self.reserve == 0
    }

    /// Rounds left, loaded and spare, in magazines (for deciding when to go and resupply).
    pub fn magazines_left(&self) -> f32 {
        (self.ammo + self.reserve) as f32 / self.kind.spec().magazine as f32
    }

    /// Add `n` magazines' worth of spare rounds (up to the most you can carry). Returns whether
    /// anything was added.
    pub fn give_magazines(&mut self, n: u16) -> bool {
        let spec = self.kind.spec();
        let add = (spec.magazine * n).min(spec.max_reserve().saturating_sub(self.reserve));
        self.reserve += add;
        add > 0
    }
}

/// Advance the weapon by one tick. Returns `true` if it fired a shot this tick.
pub fn step_weapon(weapon: &mut Weapon, input: &PlayerInput, alive: bool) -> bool {
    let spec = weapon.kind.spec();
    weapon.cooldown = weapon.cooldown.saturating_sub(1);
    if weapon.reload > 0 {
        weapon.reload -= 1;
        if weapon.reload == 0 {
            // Top the magazine up from what's spare.
            let take = (spec.magazine - weapon.ammo).min(weapon.reserve);
            weapon.ammo += take;
            weapon.reserve -= take;
        }
        return false;
    }
    if !alive {
        return false;
    }
    if input.reload && weapon.ammo < spec.magazine && weapon.reserve > 0 {
        weapon.reload = spec.reload_ticks;
        return false;
    }
    if !input.fire || weapon.cooldown > 0 {
        return false;
    }
    if weapon.ammo == 0 {
        // Pulling the trigger on an empty magazine starts a reload (if there's anything to load).
        if weapon.reserve > 0 {
            weapon.reload = spec.reload_ticks;
        }
        return false;
    }
    weapon.ammo -= 1;
    weapon.cooldown = spec.fire_interval;
    true
}

/// Unit vector the player is looking along.
pub fn look_direction(look: &Look) -> Vec3 {
    Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0) * Vec3::NEG_Z
}

/// Where a shot starts, and its initial velocity. Shots leave from the eye, so they go exactly
/// where the crosshair points. The client draws them starting from the gun barrel instead.
pub fn shot_from(feet: Vec3, look: &Look, shot: ShotKind) -> (Vec3, Vec3) {
    (feet + Vec3::Y * EYE_HEIGHT, look_direction(look) * shot.spec().speed)
}

/// Advance a projectile by `dt`. Returns the segment it travelled.
pub fn step_projectile(pos: &mut Vec3, vel: &mut Vec3, gravity: f32, dt: f32) -> (Vec3, Vec3) {
    let start = *pos;
    vel.y -= gravity * dt;
    *pos += *vel * dt;
    (start, *pos)
}

/// One fixed tick of projectile movement.
pub fn step_projectile_tick(pos: &mut Vec3, vel: &mut Vec3, shot: ShotKind) -> (Vec3, Vec3) {
    step_projectile(pos, vel, shot.spec().gravity, DT)
}

pub const ROCKET_SPEED: f32 = 66.0;
/// The launched grenade's muzzle velocity (m/s) and drop (m/s²).
pub const GRENADE_SPEED: f32 = 48.0;
pub const GRENADE_GRAVITY: f32 = 14.0;
/// The ranges marked on the grenade launcher's sight (metres).
pub const GRENADE_SIGHT_RANGES: [f32; 4] = [25.0, 50.0, 75.0, 100.0];

/// How far above the line to a target `range` metres away (on the level) to aim a shot of `speed`
/// and `gravity` to land on it: the elevation (radians) of the flatter of the two arcs, or `None`
/// if it can't reach. Exact for the tick-by-tick flight (`step_projectile`), which drops half a
/// tick's worth of gravity more than a smooth arc: as if it started `gravity * DT / 2` slower
/// upwards. So solve `speed * sin(a) = gravity / 2 * (range / (speed * cos(a)) + DT)`.
pub fn lob_angle(range: f32, speed: f32, gravity: f32) -> Option<f32> {
    let mut a = 0.0f32;
    for _ in 0..6 {
        let s = gravity * range / (speed * speed) + gravity * DT * a.cos() / speed;
        if s > 1.0 {
            return None;
        }
        a = 0.5 * s.asin();
    }
    Some(a)
}
/// How fast a guided rocket can turn towards where its shooter is aiming (radians per second).
pub const ROCKET_TURN_RATE: f32 = 2.4;
/// How far ahead the shooter's aim is projected to find what they're pointing at.
pub const ROCKET_GUIDE_RANGE: f32 = 400.0;
/// Ticks to put one weapon away and bring out the other.
pub const SWITCH_TICKS: u16 = 32;

/// Turn a guided rocket's velocity towards `target` by at most the turn rate for one tick,
/// keeping its speed.
pub fn steer_rocket(pos: Vec3, vel: &mut Vec3, target: Vec3) {
    steer_towards(pos, vel, target, ROCKET_TURN_RATE);
}

/// Turn a velocity towards `target` by at most `turn_rate` (rad/s) for one tick, keeping its speed.
pub fn steer_towards(pos: Vec3, vel: &mut Vec3, target: Vec3, turn_rate: f32) {
    let speed = vel.length();
    let (Some(dir), Some(want)) = (vel.try_normalize(), (target - pos).try_normalize()) else {
        return;
    };
    let angle = dir.angle_between(want);
    let max = turn_rate * DT;
    let new_dir = if angle <= max {
        want
    } else {
        // Rotate about the axis between them (any perpendicular one if they're opposite).
        let axis = dir.cross(want).try_normalize().unwrap_or_else(|| dir.any_orthonormal_vector());
        Quat::from_axis_angle(axis, max) * dir
    };
    *vel = new_dir * speed;
}

/// Bring out the weapon in the slot the player asks for (`input.slot`: 1 primary, 2 secondary,
/// 0 no preference). Switching takes [`SWITCH_TICKS`] and drops any reload in progress.
pub fn step_loadout(weapon: &mut Weapon, loadout: &mut crate::protocol::Loadout, input: &PlayerInput, alive: bool) {
    let want_secondary = match input.slot {
        1 => false,
        2 => true,
        _ => return,
    };
    if !alive || want_secondary == loadout.secondary_active {
        return;
    }
    let Some(other) = loadout.holstered.as_mut() else {
        return;
    };
    core::mem::swap(weapon, other);
    other.reload = 0;
    weapon.cooldown = weapon.cooldown.max(SWITCH_TICKS);
    loadout.secondary_active = want_secondary;
}

/// Splash damage at `distance` from an explosion's centre.
pub fn splash_at(radius: f32, damage: u16, distance: f32) -> u16 {
    if distance >= radius {
        0
    } else {
        (damage as f32 * (1.0 - distance / radius)).round() as u16
    }
}

/// Where the segment `a -> b` first hits the level (blocks or ground), as a fraction of the way
/// along it.
pub fn level_hit(a: Vec3, b: Vec3, rubble: &crate::level::Rubble) -> Option<f32> {
    let mut best = crate::terrain::grid().segment_hit_surface(a, b);
    for block in crate::movement::solid_blocks(rubble) {
        if let Some(t) = block.aabb().segment_hit(a, b)
            && best.is_none_or(|bt| t < bt)
        {
            best = Some(t);
        }
    }
    best
}

/// Where a shot fired from `at` with `vel` (dropping with `gravity`) first hits the level, flying
/// for at most `ticks`, tick by tick as the server flies it. `None` if it's still in the air when
/// it's gone. Blocks are only tested against the stretch of path they could touch, so a long arc
/// stays cheap enough to trace every frame (the gun sights do).
pub fn trace_shot(mut at: Vec3, mut vel: Vec3, gravity: f32, ticks: u16, rubble: &crate::level::Rubble) -> Option<Vec3> {
    const CHUNK: usize = 16;
    let mut path = Vec::with_capacity(ticks as usize + 1);
    path.push(at);
    for _ in 0..ticks {
        step_projectile(&mut at, &mut vel, gravity, DT);
        path.push(at);
    }
    let grid = crate::terrain::grid();
    for chunk in path.windows(2).collect::<Vec<_>>().chunks(CHUNK) {
        let (lo, hi) = chunk.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), w| (lo.min(w[0]).min(w[1]), hi.max(w[0]).max(w[1])));
        let near: Vec<Aabb> = crate::movement::solid_blocks(rubble)
            .map(|b| b.aabb())
            .filter(|a| a.min.cmple(hi).all() && a.max.cmpge(lo).all())
            .collect();
        for w in chunk {
            let mut best = grid.segment_hit_surface(w[0], w[1]);
            for a in &near {
                if let Some(t) = a.segment_hit(w[0], w[1])
                    && best.is_none_or(|bt| t < bt)
                {
                    best = Some(t);
                }
            }
            if let Some(t) = best {
                return Some(w[0].lerp(w[1], t));
            }
        }
    }
    None
}

/// Hitboxes for a player standing at `feet`: `(box, is_head)`. They're a little larger than the
/// visible model, which makes small fast projectiles feel fair.
pub fn hitboxes(feet: Vec3) -> [(Aabb, bool); 2] {
    [
        (Aabb::new(feet + Vec3::Y * 0.67, Vec3::new(0.45, 0.67, 0.45)), false),
        (Aabb::new(feet + Vec3::Y * 1.57, Vec3::splat(0.3)), true),
    ]
}

/// Where the segment `a -> b` first hits a player standing at `feet`, and whether it was the head.
pub fn player_hit(a: Vec3, b: Vec3, feet: Vec3) -> Option<(f32, bool)> {
    player_hit_in(a, b, feet, false)
}

/// [`player_hit`], for someone who may be `sitting` in a vehicle: then only from the hips up (the
/// sitting poses keep the hips where they are standing and fold the legs away, so a seat's
/// position is well below the body: under the Wasp's hull, even).
pub fn player_hit_in(a: Vec3, b: Vec3, feet: Vec3, sitting: bool) -> Option<(f32, bool)> {
    let mut boxes = hitboxes(feet);
    if sitting {
        boxes[0].0 = Aabb::new(feet + Vec3::Y * 1.09, Vec3::new(0.45, 0.25, 0.45));
    }
    boxes
        .into_iter()
        .filter_map(|(aabb, head)| aabb.segment_hit(a, b).map(|t| (t, head)))
        .min_by(|x, y| x.0.total_cmp(&y.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_sitting_is_only_hit_from_the_hips_up() {
        let feet = Vec3::ZERO;
        let at = |y: f32, sitting: bool| player_hit_in(Vec3::new(0.0, y, 5.0), Vec3::new(0.0, y, -5.0), feet, sitting);
        // Where their legs would be standing: a hit standing, nothing sitting.
        assert!(at(0.4, false).is_some() && at(0.4, true).is_none());
        // The chest and the head, either way.
        assert_eq!(at(1.1, true).map(|h| h.1), Some(false));
        assert_eq!(at(1.6, true).map(|h| h.1), Some(true));
    }

    fn firing() -> PlayerInput {
        PlayerInput { fire: true, ..default() }
    }

    #[test]
    fn fire_rate_and_magazine() {
        let mut w = Weapon::new(WeaponKind::Rifle);
        let mut shots = 0;
        for _ in 0..(WeaponKind::Rifle.spec().fire_interval as usize * 10) {
            shots += step_weapon(&mut w, &firing(), true) as usize;
        }
        assert_eq!(shots, 10);
        assert_eq!(w.ammo, WeaponKind::Rifle.spec().magazine - 10);
    }

    #[test]
    fn empty_magazine_reloads() {
        let mut w = Weapon { ammo: 0, ..Weapon::new(WeaponKind::Rifle) };
        assert!(!step_weapon(&mut w, &firing(), true));
        assert!(w.is_reloading());
        for _ in 0..WeaponKind::Rifle.spec().reload_ticks {
            assert!(!step_weapon(&mut w, &firing(), true));
        }
        assert_eq!(w.ammo, WeaponKind::Rifle.spec().magazine);
        assert!(step_weapon(&mut w, &firing(), true));
    }

    #[test]
    fn reloading_draws_on_spare_magazines_until_they_run_out() {
        let spec = WeaponKind::Rifle.spec();
        let mut w = Weapon::new(WeaponKind::Rifle);
        assert_eq!(w.reserve, spec.magazine * 4);
        let mut shots = 0;
        for _ in 0..20_000 {
            shots += step_weapon(&mut w, &firing(), true) as usize;
        }
        // The loaded magazine and four spares, then nothing: no reload with nothing to load.
        assert_eq!(shots, spec.magazine as usize * 5);
        assert!(w.is_dry() && !w.is_reloading());
        // A partial reload when there's less than a magazine spare.
        w.reserve = 10;
        assert!(!step_weapon(&mut w, &firing(), true));
        for _ in 0..spec.reload_ticks {
            step_weapon(&mut w, &PlayerInput::default(), true);
        }
        assert_eq!((w.ammo, w.reserve), (10, 0));
        // Resupplying tops up the spares, but no further than you can carry.
        assert!(w.give_magazines(2));
        assert_eq!(w.reserve, spec.magazine * 2);
        assert!(w.give_magazines(9));
        assert!(w.is_full());
        assert!(!w.give_magazines(1));
    }

    #[test]
    fn switching_weapons_takes_a_moment_and_keeps_both_magazines() {
        use crate::protocol::Loadout;
        let mut w = Weapon::new(WeaponKind::Carbine);
        let mut l = Loadout::for_class(crate::classes::Class::Engineer);
        w.ammo = 5;
        let to = |slot| PlayerInput { slot, fire: true, ..default() };
        step_loadout(&mut w, &mut l, &to(2), true);
        assert_eq!(w.kind, WeaponKind::Launcher);
        assert!(l.secondary_active);
        // Can't fire straight away.
        let fired: usize = (0..SWITCH_TICKS - 1).map(|_| step_weapon(&mut w, &to(2), true) as usize).sum();
        assert_eq!(fired, 0);
        assert!(step_weapon(&mut w, &to(2), true));
        // Back to the carbine, with the 5 rounds it had.
        step_loadout(&mut w, &mut l, &to(1), true);
        assert_eq!((w.kind, w.ammo), (WeaponKind::Carbine, 5));
        assert_eq!(l.holstered.unwrap().ammo, 0, "the rocket was fired");
        // Asking again does nothing; classes without a second weapon can't switch.
        step_loadout(&mut w, &mut l, &to(1), true);
        assert_eq!(w.kind, WeaponKind::Carbine);
        let mut carbine = Weapon::new(WeaponKind::Carbine);
        let mut none = Loadout::for_class(crate::classes::Class::Medic);
        step_loadout(&mut carbine, &mut none, &to(2), true);
        assert_eq!(carbine.kind, WeaponKind::Carbine);
    }

    #[test]
    fn rockets_turn_towards_the_aim_at_a_limited_rate() {
        let pos = Vec3::ZERO;
        let mut vel = Vec3::NEG_Z * ROCKET_SPEED;
        // Aim straight to the side: it turns a little each tick, keeping its speed.
        steer_rocket(pos, &mut vel, Vec3::X * 100.0);
        let turned = Vec3::NEG_Z.angle_between(vel.normalize());
        assert!((turned - ROCKET_TURN_RATE * DT).abs() < 1e-4, "{turned}");
        assert!((vel.length() - ROCKET_SPEED).abs() < 1e-3);
        // A small correction is made at once.
        let mut vel = Vec3::NEG_Z * ROCKET_SPEED;
        steer_rocket(pos, &mut vel, Vec3::new(0.5, 0.0, -100.0));
        assert!(vel.normalize().distance(Vec3::new(0.5, 0.0, -100.0).normalize()) < 1e-4);
    }

    #[test]
    fn dead_players_cannot_fire() {
        let mut w = Weapon::new(WeaponKind::Rifle);
        assert!(!step_weapon(&mut w, &firing(), false));
        assert_eq!(w.ammo, WeaponKind::Rifle.spec().magazine);
    }

    #[test]
    fn segment_hits_box_front_face() {
        let b = Aabb::new(Vec3::ZERO, Vec3::ONE);
        let t = b.segment_hit(Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, -5.0)).unwrap();
        assert!((t - 0.4).abs() < 1e-5, "{t}");
        assert!(b.segment_hit(Vec3::new(2.0, 0.0, 5.0), Vec3::new(2.0, 0.0, -5.0)).is_none());
        // Stops short of the box.
        assert!(b.segment_hit(Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, 2.0)).is_none());
    }

    #[test]
    fn the_grenade_sight_marks_are_where_grenades_land() {
        for range in GRENADE_SIGHT_RANGES {
            let angle = lob_angle(range, GRENADE_SPEED, GRENADE_GRAVITY).unwrap();
            let mut pos = Vec3::ZERO;
            let mut vel = Vec3::new(0.0, angle.sin(), -angle.cos()) * ShotKind::Grenade.spec().speed;
            loop {
                let (a, b) = step_projectile_tick(&mut pos, &mut vel, ShotKind::Grenade);
                if b.y < 0.0 {
                    let landed = -a.lerp(b, a.y / (a.y - b.y)).z;
                    assert!((landed - range).abs() < 0.5, "{range} m mark lands at {landed}");
                    break;
                }
            }
        }
        assert!(lob_angle(500.0, GRENADE_SPEED, GRENADE_GRAVITY).is_none(), "out of reach");
    }

    #[test]
    fn a_shell_lobbed_high_comes_back_down_before_it_expires() {
        let spec = ShotKind::Shell.spec();
        let up = 0.85f32;
        let at = crate::map::test_range() + Vec3::Y * 2.0;
        let vel = Vec3::new(0.0, up.sin(), -up.cos()) * spec.speed;
        let landing = trace_shot(at, vel, spec.gravity, spec.lifetime_ticks, &crate::level::NO_RUBBLE);
        assert!(landing.is_some(), "still in the air when it's gone");
    }

    #[test]
    fn headshot_vs_bodyshot() {
        let feet = Vec3::new(0.0, 0.0, -10.0);
        let head = player_hit(Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 1.6, -20.0), feet).unwrap();
        assert!(head.1, "aiming at head height should be a headshot");
        let body = player_hit(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -20.0), feet).unwrap();
        assert!(!body.1);
        assert!(player_hit(Vec3::new(0.0, 2.5, 0.0), Vec3::new(0.0, 2.5, -20.0), feet).is_none());
    }

    #[test]
    fn the_smg_is_only_deadly_up_close() {
        let smg = ShotKind::Smg.spec();
        let rifle = ShotKind::Rifle.spec();
        let hits_to_kill = |s: &ShotSpec, d: f32| MAX_HEALTH.div_ceil(s.damage_at(s.body_damage, d));
        let secs_to_kill = |w: WeaponKind, d: f32| {
            let s = w.spec();
            (hits_to_kill(&s.shot.spec(), d) - 1) as f32 * s.fire_interval as f32 * DT
        };
        // Up close it out-kills the rifle; at 30 m it's far worse, and past ~40 m it can't reach.
        assert!(secs_to_kill(WeaponKind::Smg, 8.0) < secs_to_kill(WeaponKind::Rifle, 8.0));
        assert!(secs_to_kill(WeaponKind::Smg, 30.0) > secs_to_kill(WeaponKind::Rifle, 30.0) * 1.3);
        assert!((35.0..45.0).contains(&smg.reach()), "{}", smg.reach());
        // Others don't fall off.
        assert_eq!(rifle.damage_at(rifle.body_damage, 80.0), rifle.body_damage);
    }

    #[test]
    fn the_carbine_wins_up_close_and_the_rifle_further_out() {
        let secs_to_kill = |w: WeaponKind, d: f32| {
            let s = w.spec();
            let shot = s.shot.spec();
            (MAX_HEALTH.div_ceil(shot.damage_at(shot.body_damage, d)) - 1) as f32 * s.fire_interval as f32 * DT
        };
        assert!(secs_to_kill(WeaponKind::Carbine, 15.0) < secs_to_kill(WeaponKind::Rifle, 15.0));
        assert!(secs_to_kill(WeaponKind::Carbine, 40.0) > secs_to_kill(WeaponKind::Rifle, 40.0) * 1.15);
        assert!(secs_to_kill(WeaponKind::Carbine, 60.0) > secs_to_kill(WeaponKind::Rifle, 60.0) * 1.4);
    }

    #[test]
    fn splash_falls_off_with_distance() {
        assert_eq!(splash_at(6.0, 100, 0.0), 100);
        assert_eq!(splash_at(6.0, 100, 3.0), 50);
        assert_eq!(splash_at(6.0, 100, 6.5), 0);
    }

    #[test]
    fn shots_hit_the_ground() {
        let ground = crate::map::test_range();
        let t = level_hit(ground + Vec3::Y, ground - Vec3::Y, &crate::level::NO_RUBBLE).unwrap();
        assert!((t - 0.5).abs() < 1e-3, "{t}");
    }
}

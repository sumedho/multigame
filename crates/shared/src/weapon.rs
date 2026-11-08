//! Weapons: fire rate, ammo and reload rules, projectile ballistics, splash damage and hitboxes.
//!
//! Everything is data: a [`WeaponKind`] has a [`WeaponSpec`] (handling) that fires a [`ShotKind`]
//! with a [`ShotSpec`] (ballistics and damage). Vehicle guns use shot kinds too.
//!
//! Firing is predicted (the client runs `step_weapon` too, so shots leave instantly), but whether
//! a projectile hits anyone is decided only by the server.

use crate::level::Aabb;
use crate::movement::{DT, EYE_HEIGHT, level_blocks};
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
}

pub struct WeaponSpec {
    pub name: &'static str,
    /// Ticks between shots.
    pub fire_interval: u16,
    pub magazine: u16,
    pub reload_ticks: u16,
    pub shot: ShotKind,
}

impl WeaponKind {
    pub fn spec(self) -> WeaponSpec {
        match self {
            // ~9.1 shots/s, 1.75s reload. 9 body hits (~0.9s) to kill.
            WeaponKind::Rifle => WeaponSpec { name: "Plasma rifle", fire_interval: 7, magazine: 30, reload_ticks: 112, shot: ShotKind::Rifle },
            // ~10.7 shots/s, 1.5s reload. 10 body hits (~0.85s) to kill, but less reach.
            WeaponKind::Carbine => WeaponSpec { name: "Carbine", fire_interval: 6, magazine: 24, reload_ticks: 96, shot: ShotKind::Carbine },
            // ~1.6 shots/s, 2.3s reload.
            WeaponKind::Marksman => WeaponSpec { name: "Marksman rifle", fire_interval: 40, magazine: 6, reload_ticks: 150, shot: ShotKind::Marksman },
        }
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
        };
        match self {
            ShotKind::Rifle => bullet(PROJECTILE_SPEED, BODY_DAMAGE, HEAD_DAMAGE, BODY_DAMAGE),
            ShotKind::Carbine => bullet(140.0, 10, 24, 10),
            // Three body shots, or one to the head.
            ShotKind::Marksman => ShotSpec { gravity: 2.0, lifetime_ticks: 128, ..bullet(320.0, 45, 120, 30) },
            ShotKind::Shell => ShotSpec {
                speed: 90.0,
                gravity: 9.0,
                lifetime_ticks: 192,
                body_damage: 150,
                head_damage: 150,
                vehicle_damage: 280,
                splash_radius: 6.0,
                splash_damage: 150,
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
            },
        }
    }
}

// Rifle numbers, which the tests and the original HUD use.
/// The plasma rifle's damage. Time to kill is a bit under a second: long enough to react, take
/// cover or get healed.
pub const BODY_DAMAGE: u16 = 12;
pub const HEAD_DAMAGE: u16 = 30;
pub const PROJECTILE_SPEED: f32 = 150.0;

impl Weapon {
    pub fn new(kind: WeaponKind) -> Self {
        Self { kind, cooldown: 0, ammo: kind.spec().magazine, reload: 0 }
    }

    pub fn is_reloading(&self) -> bool {
        self.reload > 0
    }
}

/// Advance the weapon by one tick. Returns `true` if it fired a shot this tick.
pub fn step_weapon(weapon: &mut Weapon, input: &PlayerInput, alive: bool) -> bool {
    let spec = weapon.kind.spec();
    weapon.cooldown = weapon.cooldown.saturating_sub(1);
    if weapon.reload > 0 {
        weapon.reload -= 1;
        if weapon.reload == 0 {
            weapon.ammo = spec.magazine;
        }
        return false;
    }
    if !alive {
        return false;
    }
    if input.reload && weapon.ammo < spec.magazine {
        weapon.reload = spec.reload_ticks;
        return false;
    }
    if !input.fire || weapon.cooldown > 0 {
        return false;
    }
    if weapon.ammo == 0 {
        // Pulling the trigger on an empty magazine starts a reload.
        weapon.reload = spec.reload_ticks;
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
pub fn level_hit(a: Vec3, b: Vec3) -> Option<f32> {
    let mut best = crate::terrain::segment_hit(a, b);
    for block in level_blocks() {
        if let Some(t) = block.aabb().segment_hit(a, b)
            && best.is_none_or(|bt| t < bt)
        {
            best = Some(t);
        }
    }
    best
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
    hitboxes(feet)
        .into_iter()
        .filter_map(|(aabb, head)| aabb.segment_hit(a, b).map(|t| (t, head)))
        .min_by(|x, y| x.0.total_cmp(&y.0))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn headshot_vs_bodyshot() {
        let feet = Vec3::new(0.0, 0.0, -10.0);
        let head = player_hit(Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 1.6, -20.0), feet).unwrap();
        assert!(head.1, "aiming at head height should be a headshot");
        let body = player_hit(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -20.0), feet).unwrap();
        assert!(!body.1);
        assert!(player_hit(Vec3::new(0.0, 2.5, 0.0), Vec3::new(0.0, 2.5, -20.0), feet).is_none());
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
        let t = level_hit(ground + Vec3::Y, ground - Vec3::Y).unwrap();
        assert!((t - 0.5).abs() < 1e-3, "{t}");
    }
}

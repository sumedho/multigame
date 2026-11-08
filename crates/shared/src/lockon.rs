//! Anti-aircraft lock-on and flares.
//!
//! An engineer with the launcher out who holds the crosshair on an enemy aircraft (the gunship, or
//! a Wasp flying high) builds up a lock; firing with a full lock launches a homing missile instead
//! of a steered rocket. The pilot hears the lock building and the missile coming, and can drop
//! flares (X): they break every lock on the aircraft, divert missiles already after it, and stop
//! new locks while they burn, then take a while to recharge. One engineer drives a gunship off; two
//! working together (one baiting the flares) bring it down.
//!
//! The server decides all of it (`server::combat`); these components are replicated so the HUDs
//! can show it.

use crate::vehicle::Vehicle;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// Ticks of holding the crosshair on a target to lock it (1.2 s).
pub const LOCK_TICKS: u16 = 77;
/// Furthest a lock reaches.
pub const LOCK_RANGE: f32 = 220.0;
/// How close to the crosshair the target has to be (radians; more generous close up, see
/// [`lock_cone`]).
pub const LOCK_CONE: f32 = 0.07;
/// Ticks a lock survives with the target briefly out of the crosshair (or behind something).
pub const LOCK_GRACE: u16 = 12;
/// A Wasp can be locked only this high above the ground: skimming low is its defence.
pub const WASP_LOCK_HEIGHT: f32 = 10.0;
/// Flares burn this long (and while they do, nothing can lock on)...
pub const FLARE_BURN_TICKS: u16 = 192;
/// ...and can be dropped again this long after they were dropped (20 s).
pub const FLARE_COOLDOWN_TICKS: u16 = 1280;
/// A homing missile turns this fast (rad/s)...
pub const MISSILE_TURN_RATE: f32 = 2.6;
/// ...and loses its target if it gets further off its nose than this (so a hard break at the last
/// moment can shake it).
pub const MISSILE_SEEKER_CONE: f32 = 1.1;

/// A player's lock-on, built up while they hold the launcher on an enemy aircraft.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct LockOn {
    #[entities]
    pub target: Option<Entity>,
    /// Ticks of lock so far, up to [`LOCK_TICKS`].
    pub progress: u16,
    /// Ticks left before a lock with the target out of view is lost.
    pub grace: u16,
}

impl LockOn {
    /// Locked on, ready to fire a homing missile.
    pub fn locked(&self) -> bool {
        self.target.is_some() && self.progress >= LOCK_TICKS
    }

    /// How far the lock has built, 0 to 1.
    pub fn fraction(&self) -> f32 {
        self.progress as f32 / LOCK_TICKS as f32
    }
}

/// An aircraft's flares.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Flares {
    /// Ticks left burning (nothing can lock on meanwhile).
    pub burning: u16,
    /// Ticks until they can be dropped again.
    pub cooldown: u16,
}

impl Flares {
    pub fn ready(&self) -> bool {
        self.cooldown == 0
    }

    /// Advance a tick; drop them if asked and ready. Returns whether they were dropped.
    pub fn step(&mut self, drop: bool) -> bool {
        self.burning = self.burning.saturating_sub(1);
        self.cooldown = self.cooldown.saturating_sub(1);
        if drop && self.ready() {
            self.burning = FLARE_BURN_TICKS;
            self.cooldown = FLARE_COOLDOWN_TICKS;
            return true;
        }
        false
    }
}

/// On a homing missile (with its [`crate::protocol::RocketMarker`]): the vehicle it's after.
/// Removed when it loses the target.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MissileMarker {
    #[entities]
    pub target: Entity,
}

/// Whether a vehicle at `pos` can be locked onto: the gunship always, a Wasp only flying high.
pub fn lockable(kind: Vehicle, pos: Vec3) -> bool {
    match kind {
        Vehicle::Gunship => true,
        Vehicle::Bike => pos.y - crate::terrain::height_at(pos) > WASP_LOCK_HEIGHT,
        Vehicle::Buggy | Vehicle::Tank => false,
    }
}

/// How far off the crosshair (radians) a target `distance` away can be and still be locked: about
/// 4 m either side close up, [`LOCK_CONE`] further out.
pub fn lock_cone(distance: f32) -> f32 {
    LOCK_CONE.max(4.0 / distance.max(1.0))
}

/// Flares that can be dropped, for vehicles that have them (the aircraft).
pub fn flares_for(kind: Vehicle) -> Option<Flares> {
    kind.is_aircraft().then(Flares::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flares_burn_then_recharge() {
        let mut f = Flares::default();
        assert!(f.step(true));
        assert!(f.burning > 0);
        // Not again until recharged.
        for _ in 0..FLARE_COOLDOWN_TICKS - 1 {
            assert!(!f.step(true));
        }
        assert_eq!(f.burning, 0);
        assert!(f.step(true));
    }

    #[test]
    fn only_aircraft_can_be_locked_and_the_wasp_only_up_high() {
        let ground = crate::map::test_range();
        assert!(lockable(Vehicle::Gunship, ground + Vec3::Y * 2.0));
        assert!(!lockable(Vehicle::Tank, ground + Vec3::Y * 50.0));
        assert!(!lockable(Vehicle::Bike, ground + Vec3::Y * 2.0));
        assert!(lockable(Vehicle::Bike, ground + Vec3::Y * (WASP_LOCK_HEIGHT + 2.0)));
    }
}

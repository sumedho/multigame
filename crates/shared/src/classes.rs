//! The four classes and their gadgets.
//!
//! | Class    | Weapon         | Gadget (G)                                                     |
//! |----------|----------------|----------------------------------------------------------------|
//! | Assault  | Plasma rifle   | Grenades (2): thrown, explode after 2s                         |
//! | Engineer | Carbine + guided launcher (2) | Hold G by a vehicle to repair and reload it; otherwise stick a charge (3) |
//! |          |                | where you're looking; F sets your charges off                  |
//! | Medic    | Carbine        | Hold G to heal / hand ammo to the nearest teammate (or heal yourself) |
//! | Recon    | Marksman rifle | Jetpack: hold G to fly (fuel recharges on the ground); RMB zoom |
//!
//! You pick a class while dead (Q cycles), and it applies when you respawn. Ammo, grenades and
//! charges are limited; see `supply` for getting more.

use crate::weapon::WeaponKind;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
pub enum Class {
    #[default]
    Assault,
    Engineer,
    Medic,
    Recon,
}

impl Class {
    pub const ALL: [Class; 4] = [Class::Assault, Class::Engineer, Class::Medic, Class::Recon];

    pub fn name(self) -> &'static str {
        match self {
            Class::Assault => "Assault",
            Class::Engineer => "Engineer",
            Class::Medic => "Medic",
            Class::Recon => "Recon",
        }
    }

    /// A second weapon, switched to with 2 (and back with 1).
    pub fn secondary(self) -> Option<WeaponKind> {
        match self {
            Class::Assault => Some(WeaponKind::GrenadeLauncher),
            Class::Engineer => Some(WeaponKind::Launcher),
            Class::Recon => Some(WeaponKind::Smg),
            _ => None,
        }
    }

    pub fn weapon(self) -> WeaponKind {
        match self {
            Class::Assault => WeaponKind::Rifle,
            Class::Engineer | Class::Medic => WeaponKind::Carbine,
            Class::Recon => WeaponKind::Marksman,
        }
    }

    /// Input encoding: 0 = no change, 1..=4 = a class.
    pub fn from_choice(choice: u8) -> Option<Class> {
        Class::ALL.get((choice as usize).checked_sub(1)?).copied()
    }

    pub fn choice(self) -> u8 {
        self as u8 + 1
    }

    pub fn next(self) -> Class {
        Class::ALL[(self as usize + 1) % Class::ALL.len()]
    }
}

pub const GRENADES: u8 = 2;
pub const CHARGES: u8 = 3;
/// Jetpack fuel, in ticks of thrust (2.5s).
pub const JET_FUEL: u16 = 160;
/// Ticks between grenade throws / charge plants.
pub const GADGET_COOLDOWN: u16 = 40;

pub const GRENADE_FUSE_TICKS: u16 = 128;
pub const GRENADE_THROW_SPEED: f32 = 18.0;
pub const GRENADE_RADIUS: f32 = 6.0;
pub const GRENADE_DAMAGE: u16 = 110;
pub const GRENADE_PUSH: f32 = 11.0;
/// Two grenades in the same spot breach a wall.
pub const GRENADE_WRECK: u16 = 70;

/// A charge on the ground or a wall also goes off when a vehicle with enemies aboard comes this
/// close (so it still works as an anti-vehicle mine).
pub const CHARGE_TRIGGER_RANGE: f32 = 1.2;
pub const CHARGE_RADIUS: f32 = 4.0;
pub const CHARGE_VEHICLE_DAMAGE: u16 = 300;
pub const CHARGE_PLAYER_DAMAGE: u16 = 90;
pub const CHARGE_PUSH: f32 = 13.0;
/// Enough to blow a hole right through a wall, or a gap across a bridge.
pub const CHARGE_WRECK: u16 = 220;
/// How far away you can stick a charge on something.
pub const CHARGE_REACH: f32 = 3.5;
/// Ticks after planting before you can set it off (so a double-tap doesn't blow you up).
pub const CHARGE_ARM_TICKS: u32 = 20;

/// How close (to a vehicle's centre / a teammate) repairing and healing work.
pub const SUPPORT_RANGE: f32 = 4.5;
/// Hull points repaired per tick.
pub const REPAIR_PER_TICK: u16 = 1;
/// Ticks per hit point healed (others / yourself).
pub const HEAL_TICKS_OTHER: u16 = 2;
pub const HEAL_TICKS_SELF: u16 = 6;

/// Per-life gadget state. Predicted (the jetpack's fuel affects movement).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Gadget {
    /// Grenades or charges left.
    pub charges: u8,
    pub cooldown: u16,
    pub fuel: u16,
}

impl Gadget {
    pub fn for_class(class: Class) -> Self {
        match class {
            Class::Assault => Gadget { charges: GRENADES, ..default() },
            Class::Engineer => Gadget { charges: CHARGES, ..default() },
            Class::Medic => Gadget::default(),
            Class::Recon => Gadget { fuel: JET_FUEL, ..default() },
        }
    }
}

/// A thrown grenade (server-simulated, replicated with its `Position`).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct GrenadeMarker;

/// A planted demolition charge (replicated with its `Position`): stuck to the ground, a wall or a
/// vehicle.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ChargeMarker(pub crate::conquest::Team);

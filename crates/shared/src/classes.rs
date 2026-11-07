//! The four classes and their gadgets.
//!
//! | Class    | Weapon         | Gadget (G)                                                     |
//! |----------|----------------|----------------------------------------------------------------|
//! | Assault  | Plasma rifle   | Grenades (2): thrown, explode after 2s                         |
//! | Engineer | Carbine        | Hold G by a vehicle to repair it; otherwise plant a mine (3)   |
//! | Medic    | Carbine        | Hold G to heal the nearest hurt teammate (or slowly yourself)  |
//! | Recon    | Marksman rifle | Jetpack: hold G to fly (fuel recharges on the ground); RMB zoom |
//!
//! You pick a class while dead (Q cycles), and it applies when you respawn.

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
pub const MINES: u8 = 3;
/// Jetpack fuel, in ticks of thrust (2.5s).
pub const JET_FUEL: u16 = 160;
/// Ticks between grenade throws / mine plants.
pub const GADGET_COOLDOWN: u16 = 40;

pub const GRENADE_FUSE_TICKS: u16 = 128;
pub const GRENADE_THROW_SPEED: f32 = 18.0;
pub const GRENADE_RADIUS: f32 = 6.0;
pub const GRENADE_DAMAGE: u16 = 110;

pub const MINE_TRIGGER_RANGE: f32 = 1.2;
pub const MINE_RADIUS: f32 = 4.0;
pub const MINE_VEHICLE_DAMAGE: u16 = 300;
pub const MINE_PLAYER_DAMAGE: u16 = 90;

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
    /// Grenades or mines left.
    pub charges: u8,
    pub cooldown: u16,
    pub fuel: u16,
}

impl Gadget {
    pub fn for_class(class: Class) -> Self {
        match class {
            Class::Assault => Gadget { charges: GRENADES, ..default() },
            Class::Engineer => Gadget { charges: MINES, ..default() },
            Class::Medic => Gadget::default(),
            Class::Recon => Gadget { fuel: JET_FUEL, ..default() },
        }
    }
}

/// A thrown grenade (server-simulated, replicated with its `Position`).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct GrenadeMarker;

/// A planted anti-vehicle mine (replicated with its `Position`).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MineMarker(pub crate::conquest::Team);

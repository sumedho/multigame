//! Resupplying: ammo crates, health packs and vehicle rearm pads placed on the map (`supplies` in
//! the map file), plus the ammo pouches dead players drop. The rules (what refills what, how
//! fast, who may use it) live here; the server applies them (`game_server::supplies`) and the
//! client draws them.
//!
//! - **Ammo crates** refill spare magazines and grenades / charges while you stand by one.
//! - **Health packs** heal when you walk over one while hurt, then come back after a while.
//! - **Pads** rearm (tank shells) and slowly repair a vehicle parked on one.
//! - **Pouches**: everyone who dies on foot drops one, with a couple of magazines in, for anyone.
//!
//! Crates and pads serve whichever team holds the nearest control point (a neutral point's serve
//! nobody), so holding a point is also holding its supplies. Health packs are for anyone.

use crate::level::Block;
use crate::map::{MapDef, SupplyKind};
use crate::terrain::Grid;
use crate::vehicle::Vehicle;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// A supply on the map, resting on the ground or a floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Supply {
    pub kind: SupplyKind,
    pub pos: Vec3,
    /// The control point whose holder it serves (ammo crates and pads).
    pub point: usize,
}

/// The game map's supplies.
pub fn supplies() -> &'static [Supply] {
    static SUPPLIES: OnceLock<Vec<Supply>> = OnceLock::new();
    SUPPLIES.get_or_init(|| supplies_in(crate::map::map(), crate::terrain::grid(), crate::movement::level_blocks()))
}

/// The supplies of any map, on its terrain and blocks.
pub fn supplies_in(m: &MapDef, grid: &Grid, blocks: &[Block]) -> Vec<Supply> {
    m.supplies
        .iter()
        .map(|s| {
            let pos = Vec3::new(s.x, rest_height(s.x, s.z, grid.height(s.x, s.z) + s.h + 0.5, grid, blocks), s.z);
            let point = (0..m.points.len())
                .min_by(|&a, &b| {
                    let d = |i: usize| Vec2::new(m.points[i].x - s.x, m.points[i].z - s.z).length();
                    d(a).total_cmp(&d(b))
                })
                .unwrap_or(0);
            Supply { kind: s.kind, pos, point }
        })
        .collect()
}

/// The top of whatever is under (x, z) no higher than `from`: a floor, or the ground.
fn rest_height(x: f32, z: f32, from: f32, grid: &Grid, blocks: &[Block]) -> f32 {
    let mut y = grid.height(x, z);
    for b in blocks {
        let a = b.aabb();
        if x >= a.min.x && x <= a.max.x && z >= a.min.z && z <= a.max.z && a.max.y <= from && a.max.y > y {
            y = a.max.y;
        }
    }
    y
}

/// The most supplies a map can have: the bits in [`SupplyState`].
pub const MAX_SUPPLIES: usize = u64::BITS as usize;

/// Which health packs are taken (bit `i` = `supplies()[i]`). Replicated on the match entity.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct SupplyState {
    pub taken: u64,
}

impl SupplyState {
    pub fn is_taken(&self, i: usize) -> bool {
        i < MAX_SUPPLIES && self.taken & (1 << i) != 0
    }

    pub fn set_taken(&mut self, i: usize, taken: bool) {
        if i < MAX_SUPPLIES {
            if taken { self.taken |= 1 << i } else { self.taken &= !(1 << i) }
        }
    }
}

/// A dropped ammo pouch (server-simulated, replicated with its `Position`).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct AmmoPouch;

/// How close (across) you need to be to an ammo crate.
pub const CRATE_RANGE: f32 = 2.5;
/// Ticks per magazine from a crate (one every 0.75s).
pub const CRATE_MAG_TICKS: u32 = 48;
/// Ticks per grenade / charge from a crate.
pub const CRATE_GADGET_TICKS: u32 = 192;

/// How close you need to walk to a health pack.
pub const MEDKIT_RANGE: f32 = 1.3;

pub fn medkit_heal(kind: SupplyKind) -> u16 {
    if kind == SupplyKind::BigMedkit { 100 } else { 40 }
}

/// Ticks until a taken health pack comes back.
pub fn medkit_respawn_ticks(kind: SupplyKind) -> u16 {
    if kind == SupplyKind::BigMedkit { 30 * 64 } else { 15 * 64 }
}

/// A vehicle's centre within this distance (across) of a pad is on it.
pub const PAD_RADIUS: f32 = 5.0;
/// Ticks per round rearmed on a pad (a tank's 12 shells in 7.5s).
pub const PAD_REARM_TICKS: u32 = 40;
/// Ticks per hull point repaired on a pad (a tank's hull in about 45s; an engineer is faster).
pub const PAD_REPAIR_TICKS: u32 = 2;
/// Ticks per round an engineer loads into a vehicle while repairing.
pub const ENGINEER_REARM_TICKS: u32 = 64;
/// Ticks per magazine a medic hands a teammate.
pub const MEDIC_AMMO_TICKS: u32 = 64;

/// Magazines in a dropped pouch.
pub const POUCH_MAGS: u16 = 2;
/// How long a pouch lies there (20s).
pub const POUCH_TICKS: u16 = 20 * 64;
pub const POUCH_RANGE: f32 = 1.5;

/// Feet within `range` (across) of a supply at `at`, and about level with it.
pub fn in_reach(at: Vec3, feet: Vec3, range: f32) -> bool {
    (feet - at).with_y(0.0).length() < range && feet.y > at.y - 1.0 && feet.y < at.y + 1.6
}

/// A vehicle of `kind` at `pos` is parked on (or hovering just over) a pad at `pad`.
pub fn on_pad(pad: Vec3, kind: Vehicle, pos: Vec3) -> bool {
    (pos - pad).with_y(0.0).length() < PAD_RADIUS && pos.y - pad.y < kind.half().y + 2.5 && pos.y > pad.y - 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplies_rest_on_floors_and_serve_the_nearest_point() {
        let all = supplies();
        assert!(all.len() <= 64, "SupplyState only has room for 64");
        for kind in SupplyKind::ALL {
            assert!(all.iter().any(|s| s.kind == kind), "the map has no {}", kind.name());
        }
        let points = crate::conquest::points();
        for s in all {
            let ground = crate::terrain::height(s.pos.x, s.pos.z);
            assert!(s.pos.y >= ground - 0.01, "{s:?} is underground");
            let d = (s.pos - points[s.point].pos).with_y(0.0).length();
            assert!(points.iter().all(|p| (s.pos - p.pos).with_y(0.0).length() >= d - 0.01));
        }
        // Not buried in a wall or pillar.
        let blocks = crate::movement::level_blocks();
        for s in all {
            let probe = s.pos + Vec3::Y * 0.4;
            assert!(
                !blocks.iter().any(|b| { let a = b.aabb(); probe.cmpgt(a.min).all() && probe.cmplt(a.max).all() }),
                "{s:?} is inside a block"
            );
        }
        // Something upstairs: a first-floor health pack sits on the floor, not the ground.
        assert!(all.iter().any(|s| s.kind.is_medkit() && s.pos.y > crate::terrain::height(s.pos.x, s.pos.z) + 3.0));
    }

    #[test]
    fn supply_state_bits() {
        let mut s = SupplyState::default();
        s.set_taken(3, true);
        s.set_taken(63, true);
        assert!(s.is_taken(3) && s.is_taken(63) && !s.is_taken(4) && !s.is_taken(200));
        s.set_taken(3, false);
        assert!(!s.is_taken(3));
    }
}

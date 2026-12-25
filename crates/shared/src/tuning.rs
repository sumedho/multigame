//! Balance overrides for experiments: `balance --tune shot.smg.body_damage=10` runs bot matches with
//! a changed number, to compare against the built-in one without editing code.
//!
//! They're set once, at startup, before anything is simulated, and the weapon and shot specs apply
//! them. Only the offline balance tool sets them: in a networked game the clients predict with the
//! built-in numbers, so a server running different ones would mispredict.
//!
//! Keys are `weapon.<kind>.<field>` ([`WeaponSpec`] fields) and `shot.<kind>.<field>` ([`ShotSpec`]
//! fields, with the falloff as `falloff_start`, `falloff_end` and `falloff_min`); kinds are the
//! enum names in snake case (`rifle`, `smg`, `autocannon`...).

use crate::weapon::{ShotKind, ShotSpec, WeaponKind, WeaponSpec};
use std::sync::OnceLock;

const WEAPONS: [(&str, WeaponKind); 6] = [
    ("rifle", WeaponKind::Rifle),
    ("carbine", WeaponKind::Carbine),
    ("marksman", WeaponKind::Marksman),
    ("launcher", WeaponKind::Launcher),
    ("smg", WeaponKind::Smg),
    ("grenade_launcher", WeaponKind::GrenadeLauncher),
];

const SHOTS: [(&str, ShotKind); 13] = [
    ("rifle", ShotKind::Rifle),
    ("carbine", ShotKind::Carbine),
    ("marksman", ShotKind::Marksman),
    ("shell", ShotKind::Shell),
    ("autocannon", ShotKind::Autocannon),
    ("rocket", ShotKind::Rocket),
    ("pulse", ShotKind::Pulse),
    ("smg", ShotKind::Smg),
    ("missile", ShotKind::Missile),
    ("grenade", ShotKind::Grenade),
    ("coax", ShotKind::Coax),
    ("wing_missile", ShotKind::WingMissile),
    ("mounted", ShotKind::Mounted),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Weapon(WeaponKind),
    Shot(ShotKind),
}

#[derive(Clone, Debug)]
struct Override {
    target: Target,
    field: String,
    value: f32,
}

static OVERRIDES: OnceLock<Vec<Override>> = OnceLock::new();

/// Set the overrides (`key=value` each). Call once, before simulating anything. Unknown keys,
/// fields or values are an error, and nothing is set.
pub fn set(pairs: &[String]) -> Result<(), String> {
    let mut parsed = Vec::new();
    for pair in pairs {
        let (key, value) = pair.split_once('=').ok_or(format!("{pair:?}: expected key=value"))?;
        let value: f32 = value.trim().parse().map_err(|_| format!("{pair:?}: {value:?} isn't a number"))?;
        let parts: Vec<&str> = key.trim().split('.').collect();
        let [group, kind, field] = parts[..] else {
            return Err(format!("{key:?}: expected weapon.<kind>.<field> or shot.<kind>.<field>"));
        };
        let target = match group {
            "weapon" => WEAPONS.iter().find(|w| w.0 == kind).map(|w| Target::Weapon(w.1)),
            "shot" => SHOTS.iter().find(|s| s.0 == kind).map(|s| Target::Shot(s.1)),
            _ => return Err(format!("{key:?}: expected weapon.* or shot.*")),
        }
        .ok_or(format!("{key:?}: no {group} called {kind:?}"))?;
        let o = Override { target, field: field.to_string(), value };
        // Check the field exists (on a throwaway copy).
        match target {
            Target::Weapon(w) => apply_weapon(&mut w.spec(), &o)?,
            Target::Shot(s) => apply_shot(&mut s.spec(), &o)?,
        }
        parsed.push(o);
    }
    OVERRIDES.set(parsed).map_err(|_| "tuning was already set".to_string())
}

/// The overrides in force, as `key=value` (for reports).
pub fn describe() -> Vec<String> {
    let name = |t: Target| match t {
        Target::Weapon(w) => format!("weapon.{}", WEAPONS.iter().find(|x| x.1 == w).unwrap().0),
        Target::Shot(s) => format!("shot.{}", SHOTS.iter().find(|x| x.1 == s).unwrap().0),
    };
    OVERRIDES.get().into_iter().flatten().map(|o| format!("{}.{}={}", name(o.target), o.field, o.value)).collect()
}

pub(crate) fn weapon(kind: WeaponKind, spec: &mut WeaponSpec) {
    for o in OVERRIDES.get().into_iter().flatten().filter(|o| o.target == Target::Weapon(kind)) {
        let _ = apply_weapon(spec, o);
    }
}

pub(crate) fn shot(kind: ShotKind, spec: &mut ShotSpec) {
    for o in OVERRIDES.get().into_iter().flatten().filter(|o| o.target == Target::Shot(kind)) {
        let _ = apply_shot(spec, o);
    }
}

fn whole(o: &Override) -> Result<u16, String> {
    if o.value < 0.0 || o.value > u16::MAX as f32 || o.value.fract() != 0.0 {
        return Err(format!("{}: needs a whole number from 0 to {}", o.field, u16::MAX));
    }
    Ok(o.value as u16)
}

fn apply_weapon(s: &mut WeaponSpec, o: &Override) -> Result<(), String> {
    match o.field.as_str() {
        "fire_interval" => s.fire_interval = whole(o)?.max(1),
        "magazine" => s.magazine = whole(o)?.max(1),
        "spare" => s.spare = whole(o)?,
        "reload_ticks" => s.reload_ticks = whole(o)?.max(1),
        f => return Err(format!("weapons have no {f:?} (fire_interval, magazine, spare, reload_ticks)")),
    }
    Ok(())
}

fn apply_shot(s: &mut ShotSpec, o: &Override) -> Result<(), String> {
    match o.field.as_str() {
        "speed" => s.speed = o.value,
        "gravity" => s.gravity = o.value,
        "lifetime_ticks" => s.lifetime_ticks = whole(o)?,
        "body_damage" => s.body_damage = whole(o)?,
        "head_damage" => s.head_damage = whole(o)?,
        "vehicle_damage" => s.vehicle_damage = whole(o)?,
        "splash_radius" => s.splash_radius = o.value,
        "splash_damage" => s.splash_damage = whole(o)?,
        "push" => s.push = o.value,
        "wreck" => s.wreck = whole(o)?,
        "falloff_start" => s.falloff.0 = o.value,
        "falloff_end" => s.falloff.1 = o.value,
        "falloff_min" => s.falloff.2 = o.value,
        "arm_distance" => s.arm_distance = o.value,
        f => {
            return Err(format!(
                "shots have no {f:?} (speed, gravity, lifetime_ticks, body_damage, head_damage, vehicle_damage, \
                 splash_radius, splash_damage, push, wreck, falloff_start, falloff_end, falloff_min, arm_distance)"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // (`set` can only run once per process, so the parsing is tested through a fresh check here.)
    #[test]
    fn keys_are_checked() {
        let check = |key: &str| {
            let o = |t, f: &str| Override { target: t, field: f.into(), value: 10.0 };
            let parts: Vec<&str> = key.split('.').collect();
            match parts[..] {
                ["weapon", k, f] => WEAPONS.iter().find(|w| w.0 == k).is_some_and(|w| apply_weapon(&mut w.1.spec(), &o(Target::Weapon(w.1), f)).is_ok()),
                ["shot", k, f] => SHOTS.iter().find(|s| s.0 == k).is_some_and(|s| apply_shot(&mut s.1.spec(), &o(Target::Shot(s.1), f)).is_ok()),
                _ => false,
            }
        };
        assert!(check("weapon.smg.fire_interval"));
        assert!(check("shot.smg.body_damage"));
        assert!(check("shot.marksman.falloff_end"));
        assert!(!check("weapon.smg.body_damage"));
        assert!(!check("shot.bazooka.speed"));
        assert!(!check("vehicle.tank.speed"));
        // Every kind has a name.
        for k in [WeaponKind::Rifle, WeaponKind::Carbine, WeaponKind::Marksman, WeaponKind::Launcher, WeaponKind::Smg, WeaponKind::GrenadeLauncher] {
            assert!(WEAPONS.iter().any(|w| w.1 == k));
        }
    }

    #[test]
    fn whole_numbers_only_where_they_must_be() {
        let o = Override { target: Target::Shot(ShotKind::Smg), field: "body_damage".into(), value: 9.5 };
        assert!(apply_shot(&mut ShotKind::Smg.spec(), &o).is_err());
    }
}

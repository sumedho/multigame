//! Looking, turning and aiming.

use super::*;

/// Turn rates, in radians per tick: on foot when fighting / walking, and in vehicles.
pub(super) const TURN_FIGHT: f32 = 0.09;
pub(super) const TURN_WALK: f32 = 0.16;
pub(super) const TURN_VEHICLE: f32 = 0.05;

/// Forward / strafe keys that move towards `to` while looking along `yaw`.
pub(super) fn move_towards(yaw: f32, from: Vec3, to: Vec3) -> (i8, i8) {
    let dir = (to - from).with_y(0.0).normalize_or_zero();
    // Into the look's frame: forward is -Z, right is +X.
    let local = Quat::from_rotation_y(-yaw) * dir;
    let key = |v: f32| if v > 0.38 { 1 } else if v < -0.38 { -1 } else { 0 };
    (key(-local.z), key(local.x))
}

pub(super) fn look_at(from: Vec3, to: Vec3) -> Look {
    let d = (to - from).normalize_or(Vec3::NEG_Z);
    Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.clamp(-1.0, 1.0).asin() }
}

/// Where to aim to hit a moving target with a shot of this kind: ahead of it, and above it for drop.
pub(super) fn lead(from: Vec3, target: Vec3, vel: Vec3, shot: ShotKind) -> Vec3 {
    let spec = shot.spec();
    let t = from.distance(target) / spec.speed;
    target + vel * t + Vec3::Y * 0.5 * spec.gravity * t * t
}

/// Where to aim the grenade launcher to land on `target` (moving at `vel`): at where it'll be when
/// the grenade gets there, raised by the arc's angle (the flatter arc; the highest if it's out of
/// reach).
pub(super) fn lob(from: Vec3, target: Vec3, vel: Vec3) -> Look {
    use shared::weapon::{GRENADE_GRAVITY, GRENADE_SPEED, lob_angle};
    let mut at = target;
    for _ in 0..3 {
        let range = (at - from).with_y(0.0).length();
        let angle = lob_angle(range, GRENADE_SPEED, GRENADE_GRAVITY).unwrap_or(core::f32::consts::FRAC_PI_4);
        let t = range / (GRENADE_SPEED * angle.cos()).max(1.0);
        at = target + vel.with_y(0.0) * t;
    }
    let range = (at - from).with_y(0.0).length();
    let angle = lob_angle(range, GRENADE_SPEED, GRENADE_GRAVITY).unwrap_or(core::f32::consts::FRAC_PI_4);
    let flat = look_at(from, at);
    Look { yaw: flat.yaw, pitch: flat.pitch + angle }
}

pub(super) fn wrap(a: f32) -> f32 {
    (a + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU) - core::f32::consts::PI
}

/// Turn `current` towards `wanted` by at most `rate` radians.
pub(super) fn turn_towards(current: Look, wanted: Look, rate: f32) -> Look {
    let dy = wrap(wanted.yaw - current.yaw).clamp(-rate, rate);
    let dp = (wanted.pitch - current.pitch).clamp(-rate, rate);
    Look { yaw: wrap(current.yaw + dy), pitch: current.pitch + dp }
}

pub(super) fn aim_error(a: Look, b: Look) -> f32 {
    look_direction(&a).angle_between(look_direction(&b))
}

/// A little unsteadiness, so bots miss sometimes; or well to one side, when enough others are
/// already shooting at the same human (`share_out_humans`).
pub(super) fn wobble(bot: &Bot, amount: f32) -> Look {
    let t = bot.ticks as f32 * 0.21 + bot.index as f32;
    let wide = if bot.combat.wide { f32::from(if bot.mate().is_multiple_of(2) { bot.hand } else { -bot.hand }) * 0.075 } else { 0.0 };
    Look { yaw: t.sin() * amount + wide, pitch: (t * 1.3).cos() * amount * 0.5 }
}

//! First-person character movement, run identically by the server (authoritative) and the client
//! (prediction). It must only depend on its inputs and the fixed tick length, never on frame time.

use crate::level::{Aabb, Block};
use crate::protocol::{Look, PlayerInput, Position, Velocity};
use crate::classes::{Gadget, JET_FUEL};
use crate::terrain;
use crate::vehicle::Obstacle;
use crate::FIXED_TIMESTEP_HZ;
use bevy::prelude::*;
use std::sync::OnceLock;

pub const DT: f32 = (1.0 / FIXED_TIMESTEP_HZ) as f32;

pub const PLAYER_HALF_EXTENTS: Vec3 = Vec3::new(0.4, 0.9, 0.4);
pub const EYE_HEIGHT: f32 = 1.6;

const WALK_SPEED: f32 = 6.0;
const SPRINT_SPEED: f32 = 9.5;
const GROUND_ACCEL: f32 = 70.0;
const AIR_ACCEL: f32 = 15.0;
const GRAVITY: f32 = 22.0;
/// About 1.25m of jump height, enough to get onto a 1m crate.
const JUMP_SPEED: f32 = 7.5;
const MAX_PITCH: f32 = 1.54;
/// Gap left between the player and a surface after resolving a collision.
const SKIN: f32 = 0.0005;

/// The level's blocks, built once and shared by movement and projectile code.
pub fn level_blocks() -> &'static [Block] {
    static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();
    BLOCKS.get_or_init(crate::level::blocks)
}

fn player_aabb(feet: Vec3) -> Aabb {
    Aabb::new(feet + Vec3::Y * PLAYER_HALF_EXTENTS.y, PLAYER_HALF_EXTENTS)
}

/// Whether there's something solid just under the player's feet.
fn is_grounded(feet: Vec3) -> bool {
    if feet.y <= terrain::height_at(feet) + 0.001 {
        return true;
    }
    let probe = player_aabb(feet - Vec3::Y * 0.02);
    level_blocks().iter().any(|b| probe.intersects(&b.aabb()))
}

/// The vehicle roof the player is standing on, if any.
fn standing_on(feet: Vec3, obstacles: &[Obstacle]) -> Option<&Obstacle> {
    obstacles.iter().find(|o| {
        let l = o.to_local(feet);
        l.x.abs() < o.half.x + PLAYER_HALF_EXTENTS.x
            && l.z.abs() < o.half.z + PLAYER_HALF_EXTENTS.z
            && (l.y - o.half.y).abs() < 0.08
    })
}

/// True if a player standing at `feet` would overlap the level.
pub fn collides_with_level(feet: Vec3) -> bool {
    let aabb = player_aabb(feet);
    feet.y < terrain::height_at(feet) - 0.01 || level_blocks().iter().any(|b| aabb.intersects(&b.aabb()))
}

/// Jetpack thrust on top of cancelling gravity (m/s²), and the fastest it'll climb.
const JET_ACCEL: f32 = 9.0;
const JET_MAX_CLIMB: f32 = 7.0;
const JET_AIR_ACCEL: f32 = 35.0;

/// Advance one player by one tick. Dead players still fall and can look around, but can't move.
/// `obstacles` are the vehicles in the world: you bump into them, and can ride on their roofs.
/// `jetpack` is the player's gadget if they have a jetpack (recon).
pub fn step_player(
    pos: &mut Position,
    vel: &mut Velocity,
    look: &mut Look,
    input: &PlayerInput,
    alive: bool,
    obstacles: &[Obstacle],
    jetpack: Option<&mut Gadget>,
) {
    let idle;
    let input = if alive {
        input
    } else {
        idle = PlayerInput { look: input.look, ..default() };
        &idle
    };
    look.yaw = input.look.yaw;
    look.pitch = input.look.pitch.clamp(-MAX_PITCH, MAX_PITCH);

    // Riding on a vehicle roof: get carried along with it first.
    let platform = standing_on(pos.0, obstacles).copied();
    if let Some(p) = platform {
        pos.0 += p.velocity_at(pos.0) * DT;
        // Settle onto the roof, so you don't hover just above it.
        if vel.y <= 0.0 {
            pos.y = p.top() + SKIN;
        }
    }
    let grounded = platform.is_some() || is_grounded(pos.0);
    let jetting = match jetpack {
        Some(g) => {
            let on = input.gadget && g.fuel > 0;
            if on {
                g.fuel -= 1;
            } else if grounded {
                g.fuel = (g.fuel + 1).min(JET_FUEL);
            }
            on
        }
        None => false,
    };

    // Wish direction on the horizontal plane, relative to where the player faces.
    // Facing yaw = 0 looks down -Z (Bevy's forward).
    let rot = Quat::from_rotation_y(look.yaw);
    let forward = rot * Vec3::NEG_Z;
    let right = rot * Vec3::X;
    let wish = (forward * input.forward as f32 + right * input.strafe as f32).normalize_or_zero();
    let speed = if input.sprint && input.forward > 0 { SPRINT_SPEED } else { WALK_SPEED };
    let target = wish * speed;

    // Steer horizontal velocity towards the target velocity, limited by acceleration.
    let accel = if grounded { GROUND_ACCEL } else if jetting { JET_AIR_ACCEL } else { AIR_ACCEL };
    let horiz = Vec3::new(vel.x, 0.0, vel.z);
    let delta = target - horiz;
    let max_change = accel * DT;
    let horiz = horiz + delta.clamp_length_max(max_change);
    vel.x = horiz.x;
    vel.z = horiz.z;

    if jetting {
        vel.y = (vel.y + JET_ACCEL * DT).min(JET_MAX_CLIMB);
    } else if grounded {
        if input.jump {
            vel.y = JUMP_SPEED;
        } else if vel.y < 0.0 {
            vel.y = 0.0;
        }
    } else {
        vel.y -= GRAVITY * DT;
    }

    move_and_collide(pos, vel);
    for obstacle in obstacles {
        push_out_of(obstacle, pos, vel);
    }
}

/// If the player overlaps a vehicle, push them out along the shallowest axis (in the vehicle's
/// frame). Coming down onto the roof lands you on it.
fn push_out_of(o: &Obstacle, pos: &mut Position, vel: &mut Velocity) {
    let local = o.to_local(pos.0 + Vec3::Y * PLAYER_HALF_EXTENTS.y);
    let overlap = o.half + PLAYER_HALF_EXTENTS - local.abs();
    if overlap.min_element() <= 0.0 {
        return;
    }
    let axis = if overlap.x <= overlap.y && overlap.x <= overlap.z {
        0
    } else if overlap.y <= overlap.z {
        1
    } else {
        2
    };
    let mut n = Vec3::ZERO;
    n[axis] = local[axis].signum();
    let normal = o.yaw * n;
    pos.0 += normal * (overlap[axis] + SKIN);
    // Stop moving into it, but keep the vehicle's own motion so you don't sink into its roof.
    let into = vel.0.dot(normal) - o.velocity.dot(normal);
    if into < 0.0 {
        vel.0 -= normal * into;
    }
}

/// Move one axis at a time and push the player out of any block they end up overlapping.
/// Crude, but stable and deterministic for an axis-aligned blocky world.
fn move_and_collide(pos: &mut Position, vel: &mut Velocity) {
    for axis in 0..3 {
        let step = vel.0[axis] * DT;
        if step == 0.0 {
            continue;
        }
        pos.0[axis] += step;
        let aabb = player_aabb(pos.0);
        for block in level_blocks() {
            let b = block.aabb();
            if !aabb.intersects(&b) {
                continue;
            }
            // Push back out through the face we came in from. Relative to `pos` (the feet), the
            // player spans [-h, +h] on X/Z and [0, 2h] on Y.
            let (below, above) = if axis == 1 {
                (0.0, 2.0 * PLAYER_HALF_EXTENTS.y)
            } else {
                (PLAYER_HALF_EXTENTS[axis], PLAYER_HALF_EXTENTS[axis])
            };
            pos.0[axis] = if step > 0.0 {
                b.min[axis] - above - SKIN
            } else {
                b.max[axis] + below + SKIN
            };
            vel.0[axis] = 0.0;
        }
    }

    // Ground and arena bounds.
    let ground = terrain::height_at(pos.0);
    if pos.y < ground {
        pos.y = ground;
        vel.y = vel.y.max(0.0);
    }
    let limit = crate::map::arena_half() - PLAYER_HALF_EXTENTS.x;
    pos.x = pos.x.clamp(-limit, limit);
    pos.z = pos.z.clamp(-limit, limit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pos: &mut Position, input: &PlayerInput, ticks: usize) {
        let mut vel = Velocity::default();
        let mut look = Look::default();
        for _ in 0..ticks {
            step_player(pos, &mut vel, &mut look, input, true, &[], None);
        }
    }

    #[test]
    fn walls_stop_the_player() {
        // The tower at point C spans 3m either side of it. Walk at it from the -X side.
        let c = crate::conquest::points()[2].pos;
        let mut pos = Position(c + Vec3::new(-8.0, 0.0, 0.0));
        let input = PlayerInput { strafe: 1, look: Look::default(), ..default() };
        run(&mut pos, &input, 200);
        assert!((pos.x - (c.x - 3.0 - PLAYER_HALF_EXTENTS.x)).abs() < 0.01, "{:?}", pos.0);
    }

    #[test]
    fn can_jump_onto_a_one_metre_step() {
        // The tower's bottom step is 12m to its +Z side, 1m high.
        let c = crate::conquest::points()[2].pos;
        let mut pos = Position(c + Vec3::new(0.0, 0.0, 16.0));
        let input = PlayerInput { forward: 1, jump: true, ..default() };
        run(&mut pos, &input, 40);
        assert!(pos.y >= c.y + 1.0 - 1e-3, "should be standing on or above the step: {:?}", pos.0);
    }

    #[test]
    fn players_land_on_and_ride_a_moving_vehicle() {
        let ground = crate::map::test_range();
        let vehicle = Obstacle::new(crate::vehicle::BUGGY_HALF, ground + Vec3::new(10.0, 1.0, 0.0), Quat::IDENTITY, Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO);
        let mut pos = Position(ground + Vec3::new(10.0, 1.6, 0.0));
        let mut vel = Velocity::default();
        let mut look = Look::default();
        let idle = PlayerInput::default();
        let mut v = vehicle;
        for _ in 0..64 {
            step_player(&mut pos, &mut vel, &mut look, &idle, true, &[v], None);
            v.center += v.velocity * DT;
        }
        assert!((pos.y - v.top()).abs() < 0.05, "should be standing on the roof: {:?} top {}", pos.0, v.top());
        // It lags by however far the vehicle moved during the few ticks before landing.
        assert!((pos.x - v.center.x).abs() < 0.5, "should be carried along: {:?} vs {:?}", pos.0, v.center);
    }

    #[test]
    fn players_cannot_walk_through_vehicles() {
        let ground = crate::map::test_range();
        let vehicle = Obstacle::new(crate::vehicle::BUGGY_HALF, ground + Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ZERO, Vec3::ZERO);
        let mut pos = Position(ground + Vec3::new(-6.0, 0.0, 0.0));
        let mut vel = Velocity::default();
        let mut look = Look::default();
        let walk_right = PlayerInput { strafe: 1, ..default() };
        for _ in 0..200 {
            step_player(&mut pos, &mut vel, &mut look, &walk_right, true, &[vehicle], None);
        }
        let stop = vehicle.center.x - vehicle.half.x - PLAYER_HALF_EXTENTS.x;
        assert!((pos.x - stop).abs() < 0.05, "{:?}", pos.0);
    }

    #[test]
    fn jetpack_climbs_until_the_fuel_runs_out_then_recharges() {
        let ground = crate::map::test_range();
        let mut pos = Position(ground);
        let mut vel = Velocity::default();
        let mut look = Look::default();
        let mut g = Gadget { fuel: JET_FUEL, ..default() };
        let jet = PlayerInput { gadget: true, ..default() };
        for _ in 0..JET_FUEL {
            step_player(&mut pos, &mut vel, &mut look, &jet, true, &[], Some(&mut g));
        }
        assert_eq!(g.fuel, 0);
        assert!(pos.y > ground.y + 8.0, "should have flown up: {}", pos.y);
        for _ in 0..(JET_FUEL as usize * 3) {
            step_player(&mut pos, &mut vel, &mut look, &PlayerInput::default(), true, &[], Some(&mut g));
        }
        assert!(pos.y < ground.y + 0.01, "should have landed");
        assert!(g.fuel > JET_FUEL / 2, "should be recharging: {}", g.fuel);
    }

    #[test]
    fn dead_players_cannot_move() {
        let mut pos = Position(Vec3::new(40.0, 0.0, 0.0));
        run_dead(&mut pos);
        assert_eq!(pos.x, 40.0);
    }

    fn run_dead(pos: &mut Position) {
        let mut vel = Velocity::default();
        let mut look = Look::default();
        let input = PlayerInput { forward: 1, ..default() };
        for _ in 0..64 {
            step_player(pos, &mut vel, &mut look, &input, false, &[], None);
        }
    }
}

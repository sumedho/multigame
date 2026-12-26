//! First-person character movement, run identically by the server (authoritative) and the client
//! (prediction). It must only depend on its inputs and the fixed tick length, never on frame time.

use crate::level::{Aabb, Block, Rubble};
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

/// The level's blocks that are still standing.
pub fn solid_blocks(rubble: &Rubble) -> impl Iterator<Item = &'static Block> + '_ {
    level_blocks().iter().enumerate().filter(|(i, _)| !rubble.is_destroyed(*i)).map(|(_, b)| b)
}

fn player_aabb(feet: Vec3) -> Aabb {
    Aabb::new(feet + Vec3::Y * PLAYER_HALF_EXTENTS.y, PLAYER_HALF_EXTENTS)
}

/// Whether there's something solid just under the player's feet.
pub fn is_grounded(feet: Vec3, rubble: &Rubble) -> bool {
    if feet.y <= terrain::height_at(feet) + 0.001 {
        return true;
    }
    let probe = player_aabb(feet - Vec3::Y * 0.02);
    solid_blocks(rubble).any(|b| probe.intersects(&b.aabb()))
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
pub fn collides_with_level(feet: Vec3, rubble: &Rubble) -> bool {
    let aabb = player_aabb(feet);
    feet.y < terrain::height_at(feet) - 0.01 || solid_blocks(rubble).any(|b| aabb.intersects(&b.aabb()))
}

/// In deep water you float with your feet this far under the surface (head above it), and swim
/// this fast.
pub const FLOAT_DEPTH: f32 = 1.25;
const SWIM_SPEED: f32 = 2.6;

/// Jetpack, gravity cancelled while it burns. With no keys held it lifts you straight up: thrust
/// (m/s²; more while you're still falling, so it catches a drop quickly) and the fastest it'll
/// climb. With keys held it drives you along your view instead (look up to climb, level to fly
/// flat, down to dive): this fast, turning your motion round this sharply, plus a little lift so
/// flying level still gets you off the ground and holds your height.
const JET_ACCEL: f32 = 26.0;
const JET_BRAKE: f32 = 45.0;
const JET_MAX_CLIMB: f32 = 10.0;
const JET_SPEED: f32 = 13.0;
const JET_AIR_ACCEL: f32 = 60.0;
const JET_LIFT: f32 = 2.0;

/// Advance one player by one tick. Dead players still fall and can look around, but can't move.
/// `obstacles` are the vehicles in the world: you bump into them, and can ride on their roofs.
/// `jetpack` is the player's gadget if they have a jetpack (recon). `rubble` is what's been blown
/// up.
pub fn step_player(
    pos: &mut Position,
    vel: &mut Velocity,
    look: &mut Look,
    input: &PlayerInput,
    alive: bool,
    obstacles: &[Obstacle],
    jetpack: Option<&mut Gadget>,
    rubble: &Rubble,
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
    let grounded = platform.is_some() || is_grounded(pos.0, rubble);
    let swimming = platform.is_none() && terrain::is_swimming(pos.0);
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
    let speed = if swimming {
        SWIM_SPEED
    } else if jetting {
        JET_SPEED
    } else if input.sprint && input.forward > 0 {
        SPRINT_SPEED
    } else {
        WALK_SPEED
    };
    let target = wish * speed;
    // Jetting with keys held: thrust along the view, in three dimensions (below).
    let aimed = jetting && wish != Vec3::ZERO;

    // Steer horizontal velocity towards the target velocity, limited by acceleration.
    let accel = if swimming {
        GROUND_ACCEL * 0.4
    } else if grounded {
        GROUND_ACCEL
    } else if jetting {
        JET_AIR_ACCEL
    } else {
        AIR_ACCEL
    };
    let horiz = Vec3::new(vel.x, 0.0, vel.z);
    let delta = target - horiz;
    let max_change = accel * DT;
    // In the air with no keys held you keep your momentum (so a blast can throw you); otherwise
    // steer towards where you want to go.
    let coasting = !grounded && !swimming && !jetting && wish == Vec3::ZERO;
    let horiz = if coasting || aimed { horiz } else { horiz + delta.clamp_length_max(max_change) };
    vel.x = horiz.x;
    vel.z = horiz.z;

    if aimed {
        let view = Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0) * Vec3::NEG_Z;
        let wish = (view * input.forward as f32 + right * input.strafe as f32).normalize_or_zero();
        let target = wish * JET_SPEED + Vec3::Y * JET_LIFT;
        vel.0 += (target - vel.0).clamp_length_max(JET_AIR_ACCEL * DT);
    } else if jetting {
        let thrust = if vel.y < 0.0 { JET_BRAKE } else { JET_ACCEL };
        vel.y = (vel.y + thrust * DT).min(JET_MAX_CLIMB);
    } else if swimming {
        // Float with your head up; a jump from there is a hop, enough to climb out over a bank
        // (or more, up onto a low ledge you're swimming against).
        let float = terrain::water_level(pos.x, pos.z).unwrap_or(pos.y) - FLOAT_DEPTH;
        if input.jump && pos.y >= float - 0.15 {
            vel.y = climb_out(pos.0, wish, rubble).unwrap_or(0.0).max(JUMP_SPEED * 0.75);
        } else {
            vel.y = ((float - pos.y) * 5.0).clamp(-3.0, 3.0);
        }
    } else if grounded {
        if input.jump {
            vel.y = JUMP_SPEED;
        } else if vel.y < 0.0 {
            vel.y = 0.0;
        }
    } else {
        vel.y -= GRAVITY * DT;
    }

    move_and_collide(pos, vel, rubble);
    for obstacle in obstacles {
        push_out_of(obstacle, pos, vel);
    }
}

/// How high above the water a ledge you can climb out onto may be.
const CLIMB_OUT: f32 = 1.5;

/// Swimming against a ledge (a bridge's deck, a jetty) low enough to climb out onto, with room to
/// stand on it: how fast to jump to get up there. Without it, falling through a hole in a low
/// bridge was a trap: you float up with your head in the hole, shut in by the deck all round.
fn climb_out(pos: Vec3, wish: Vec3, rubble: &Rubble) -> Option<f32> {
    if wish == Vec3::ZERO {
        return None;
    }
    let water = terrain::water_level(pos.x, pos.z)?;
    let ahead = pos + wish * 0.35;
    let body = player_aabb(ahead);
    let top = solid_blocks(rubble)
        .map(|b| b.aabb())
        .filter(|b| body.intersects(b) && b.max.y > pos.y + STEP_UP && b.max.y <= water + CLIMB_OUT)
        .map(|b| b.max.y)
        .reduce(f32::max)?;
    // (High enough for the step up to do the rest, and a bit.)
    let rise = top - STEP_UP + 0.25 - pos.y;
    (!collides_with_level(ahead.with_y(top + SKIN), rubble)).then(|| (2.0 * GRAVITY * rise).sqrt())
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

/// The highest ledge you walk straight up onto (stairs, kerbs) without jumping.
pub const STEP_UP: f32 = 0.55;

/// Move one axis at a time and push the player out of any block they end up overlapping.
/// Crude, but stable and deterministic for an axis-aligned blocky world. Walking into something
/// at most [`STEP_UP`] high lifts you onto it (stairs), if there's room.
fn move_and_collide(pos: &mut Position, vel: &mut Velocity, rubble: &Rubble) {
    for axis in 0..3 {
        let step = vel.0[axis] * DT;
        if step == 0.0 {
            continue;
        }
        pos.0[axis] += step;
        for block in solid_blocks(rubble) {
            let b = block.aabb();
            // (Recomputed per block: a step-up moves the player.)
            if !player_aabb(pos.0).intersects(&b) {
                continue;
            }
            // A step: climb onto it rather than stopping, if you'd fit up there.
            if axis != 1 {
                let rise = b.max.y - pos.0.y;
                if rise > 0.0 && rise <= STEP_UP {
                    let lifted = pos.0.with_y(b.max.y + SKIN);
                    if !collides_with_level(lifted, rubble) {
                        pos.0 = lifted;
                        continue;
                    }
                }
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
            step_player(pos, &mut vel, &mut look, input, true, &[], None, &crate::level::NO_RUBBLE);
        }
    }

    /// The house at point C (14 x 10, so its walls are 7 m either side of it on X and 5 m on Z).
    fn c() -> Vec3 {
        crate::conquest::points()[2].pos
    }

    const EAST: Look = Look { yaw: -core::f32::consts::FRAC_PI_2, pitch: 0.0 };
    const WEST: Look = Look { yaw: core::f32::consts::FRAC_PI_2, pitch: 0.0 };

    #[test]
    fn walls_stop_the_player() {
        // Walk east at the house's west wall, away from its doorway.
        let mut pos = Position(c() + Vec3::new(-11.0, 0.0, 3.0));
        run(&mut pos, &PlayerInput { forward: 1, look: EAST, ..default() }, 200);
        assert!((pos.x - (c().x - 7.0 - PLAYER_HALF_EXTENTS.x)).abs() < 0.05, "{:?}", pos.0);
    }

    #[test]
    fn low_cover_stops_you_but_you_can_vault_it() {
        // Sandbags 1.1 m high run north-south at x = c - 12 (1 m thick).
        let start = c() + Vec3::new(-15.0, 0.0, -8.0);
        let mut pos = Position(start);
        run(&mut pos, &PlayerInput { forward: 1, look: EAST, ..default() }, 128);
        assert!(pos.x < c().x - 12.5, "walked through: {:?}", pos.0);
        let mut pos = Position(start);
        run(&mut pos, &PlayerInput { forward: 1, jump: true, look: EAST, ..default() }, 128);
        assert!(pos.x > c().x - 11.5, "should have jumped over: {:?}", pos.0);
    }

    #[test]
    fn you_walk_up_stairs_to_the_first_floor_and_the_roof() {
        // The first flight runs east along the inside of the north wall.
        let mut pos = Position(c() + Vec3::new(-6.2, 0.0, 3.9));
        run(&mut pos, &PlayerInput { forward: 1, look: EAST, ..default() }, 192);
        assert!((pos.y - (c().y + 3.2)).abs() < 0.05, "should be on the first floor: {:?}", pos.0);
        // The second runs west along the south wall, from the first floor to the roof.
        let mut pos = Position(c() + Vec3::new(6.1, 3.21, -3.9));
        run(&mut pos, &PlayerInput { forward: 1, look: WEST, ..default() }, 192);
        assert!((pos.y - (c().y + 6.4)).abs() < 0.05, "should be on the roof: {:?}", pos.0);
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
            step_player(&mut pos, &mut vel, &mut look, &idle, true, &[v], None, &crate::level::NO_RUBBLE);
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
            step_player(&mut pos, &mut vel, &mut look, &walk_right, true, &[vehicle], None, &crate::level::NO_RUBBLE);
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
            step_player(&mut pos, &mut vel, &mut look, &jet, true, &[], Some(&mut g), &crate::level::NO_RUBBLE);
        }
        assert_eq!(g.fuel, 0);
        assert!(pos.y > ground.y + 8.0, "should have flown up: {}", pos.y);
        for _ in 0..(JET_FUEL as usize * 3) {
            step_player(&mut pos, &mut vel, &mut look, &PlayerInput::default(), true, &[], Some(&mut g), &crate::level::NO_RUBBLE);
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
            step_player(pos, &mut vel, &mut look, &input, false, &[], None, &crate::level::NO_RUBBLE);
        }
    }

    #[test]
    fn in_deep_water_you_float_and_can_swim_out() {
        // Dropped into the west river: you float with your head above the surface.
        let mut pos = Position(Vec3::new(-118.5, 20.0, -25.0));
        run(&mut pos, &PlayerInput::default(), 200);
        let surface = terrain::water_level(pos.x, pos.z).expect("in the river");
        assert!((pos.y - (surface - FLOAT_DEPTH)).abs() < 0.1, "floating: {:?}, surface {surface}", pos.0);
        assert!(terrain::is_swimming(pos.0));
        // Swim east: slowly, but out onto the bank.
        let before = pos.x;
        run(&mut pos, &PlayerInput { forward: 1, sprint: true, look: EAST, ..default() }, 64);
        assert!(pos.x - before < 3.0, "swimming should be slow: {}", pos.x - before);
        run(&mut pos, &PlayerInput { forward: 1, look: EAST, ..default() }, 320);
        assert!(!terrain::is_swimming(pos.0), "should have got out: {:?}", pos.0);
    }

    #[test]
    fn bridges_keep_your_feet_dry() {
        // Walk east across the west river's centre-lane bridge.
        let mut pos = Position(Vec3::new(-131.0, terrain::height(-131.0, 0.0), 0.0));
        let (mut vel, mut look) = (Velocity::default(), Look::default());
        let input = PlayerInput { forward: 1, look: EAST, ..default() };
        let mut wet = false;
        for _ in 0..400 {
            step_player(&mut pos, &mut vel, &mut look, &input, true, &[], None, &crate::level::NO_RUBBLE);
            wet |= terrain::is_swimming(pos.0);
        }
        assert!(!wet && pos.x > -105.0, "should cross dry: {:?}", pos.0);
    }
}

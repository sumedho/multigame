//! Vehicles: the hover buggy, the hover tank, the VTOL gunship and the Wasp flying bike.
//!
//! Vehicles are Avian rigid bodies. The server simulates all of them. A client normally just
//! shows them interpolated, but switches the one it's *driving* onto the predicted timeline so
//! the controls respond instantly; this module's `drive_vehicles` runs on both.
//!
//! Ground vehicles float on four spring "hover pads" (raycasts down from their corners), so they
//! pitch and roll over edges and can be launched off ramps. On top of that are arcade controls:
//! throttle, yaw steering, sideways grip, a boost and (buggy only) a hop high enough to clear a
//! wall or a one-storey building, floating down after it (`glide`), and a self-righting
//! torque. The gunship has an arcade VTOL flight model instead (see `fly`), and the Wasp its own
//! (see `fly_bike`): a skimmer that can climb only while it's going fast.
//!
//! Each kind's numbers live in its [`VehicleSpec`].

use crate::level::Aabb;
use crate::movement::{EYE_HEIGHT, level_blocks};
use crate::protocol::{Look, PlayerInput};
use crate::weapon::{ShotKind, look_direction};
use avian3d::prelude::forces::ForcesItem;
use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------------------------

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vehicle {
    Buggy,
    Tank,
    Gunship,
    /// The Wasp: a flying bike for a rider and a passenger. Fast, fragile, tricky to handle.
    Bike,
}

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct VehicleHealth(pub u16);

/// The vehicle's own gun (tank cannon, gunship autocannon), fired by the driver. Predicted.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct VehicleWeapon {
    pub cooldown: u16,
    /// Rounds left, for guns with a limited supply (the tank's shells).
    pub ammo: u16,
    /// How hot the gun is, for guns that overheat (the autocannon), up to [`HEAT_MAX`].
    pub heat: u16,
    /// Overheated: locked until it has cooled right down.
    pub overheated: bool,
    /// The second gun (the tank's machine gun) is selected, and its time to the next shot.
    pub coax_active: bool,
    pub coax_cooldown: u16,
    /// Where the gun is pointing (world yaw and pitch): it swings towards the driver's view at
    /// the gun's [`GunSpec::traverse`] rate, and shots go where it points. See [`step_turret`].
    pub aim_yaw: f32,
    pub aim_pitch: f32,
}

impl VehicleWeapon {
    /// A fully loaded, cool gun for this vehicle.
    pub fn full(kind: Vehicle) -> Self {
        Self { ammo: kind.spec().gun.map_or(0, |g| g.magazine), ..default() }
    }

    /// Whether it's short of rounds (guns without a limit never are).
    pub fn needs_ammo(&self, kind: Vehicle) -> bool {
        kind.spec().gun.is_some_and(|g| self.ammo < g.magazine)
    }

    /// Load `n` more rounds (up to a full load). Returns whether anything was added.
    pub fn rearm(&mut self, kind: Vehicle, n: u16) -> bool {
        let Some(gun) = kind.spec().gun else {
            return false;
        };
        let add = n.min(gun.magazine.saturating_sub(self.ammo));
        self.ammo += add;
        add > 0
    }
}

/// Missiles on a vehicle's racks (the gunship's), fired by whoever is in its [`Seat::Weapons`]
/// seat: one per pull of the trigger, steered towards their crosshair while they keep it held
/// (`ShotKind::WingMissile`). Server-side, replicated for the HUD. Rearmed on a pad or by an
/// engineer, like the tank's shells.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MissileRack {
    pub ammo: u16,
    pub cooldown: u16,
    /// The trigger was down last tick (holding it steers; it doesn't fire the next one).
    pub held: bool,
}

/// How many missiles the gunship carries, and the ticks between launches.
pub const MISSILE_RACK: u16 = 6;
pub const MISSILE_INTERVAL: u16 = 64;
/// Where they leave from: the racks under the stub wings (alternating), in the vehicle's frame.
pub const MISSILE_PYLONS: [Vec3; 2] = [Vec3::new(-1.55, -0.1, -0.3), Vec3::new(1.55, -0.1, -0.3)];
/// A missile leaves at most this far off the nose (radians); steering does the rest.
pub const MISSILE_LAUNCH_CONE: f32 = 0.6;
/// The gunner's sight: a sensor on the nose, in the vehicle's frame. They look (and steer
/// missiles) from here.
pub const WEAPONS_SIGHT: Vec3 = Vec3::new(0.0, -0.05, -3.7);

impl MissileRack {
    /// Full racks for vehicles that have them.
    pub fn for_vehicle(kind: Vehicle) -> Option<Self> {
        (kind == Vehicle::Gunship).then_some(Self { ammo: MISSILE_RACK, cooldown: 0, held: false })
    }

    pub fn needs_ammo(&self) -> bool {
        self.ammo < MISSILE_RACK
    }

    /// Load `n` more (up to full racks). Returns whether anything was added.
    pub fn rearm(&mut self, n: u16) -> bool {
        let add = n.min(MISSILE_RACK - self.ammo.min(MISSILE_RACK));
        self.ammo += add;
        add > 0
    }

    /// One tick. Returns `true` if a missile leaves: on a fresh pull of the trigger, with one
    /// left and the last one clear.
    pub fn step(&mut self, fire: bool) -> bool {
        self.cooldown = self.cooldown.saturating_sub(1);
        let pulled = fire && !self.held;
        self.held = fire;
        if !pulled || self.cooldown > 0 || self.ammo == 0 {
            return false;
        }
        self.ammo -= 1;
        self.cooldown = MISSILE_INTERVAL;
        true
    }
}

/// The state of a vehicle's mounted gun ([`VehicleSpec::mount`], the buggy's): fired by whoever
/// is in its [`Seat::Weapons`] seat, aimed where they look. Server-side, replicated for the HUD
/// (it isn't on the predicted [`VehicleWeapon`], which is the driver's).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct MountedGun {
    pub cooldown: u16,
    pub heat: u16,
    pub overheated: bool,
}

impl MountedGun {
    pub fn for_vehicle(kind: Vehicle) -> Option<Self> {
        kind.spec().mount.map(|_| Self::default())
    }

    /// One tick. Returns `true` if it fires.
    pub fn step(&mut self, gun: &GunSpec, fire: bool) -> bool {
        self.cooldown = self.cooldown.saturating_sub(1);
        self.heat = self.heat.saturating_sub(HEAT_COOL);
        if self.heat == 0 {
            self.overheated = false;
        }
        if !fire || self.cooldown > 0 || self.overheated {
            return false;
        }
        self.cooldown = gun.interval;
        self.heat = (self.heat + gun.heat_per_shot).min(HEAT_MAX);
        self.overheated = self.heat == HEAT_MAX;
        true
    }
}

/// Swing a vehicle's gun towards where its driver is looking, one tick's worth (straight there
/// for guns with no [`GunSpec::traverse`] limit). Only arithmetic, so the driver's client and the
/// server agree.
pub fn step_turret(kind: Vehicle, weapon: &mut VehicleWeapon, look: &Look) {
    let Some(gun) = kind.spec().gun else {
        return;
    };
    let pitch = look.pitch.clamp(gun.min_pitch, gun.max_pitch);
    if gun.traverse <= 0.0 {
        (weapon.aim_yaw, weapon.aim_pitch) = (look.yaw, pitch);
        return;
    }
    let step = gun.traverse * crate::movement::DT;
    // The short way round.
    let turn = look.yaw - weapon.aim_yaw;
    let turn = turn - core::f32::consts::TAU * (turn / core::f32::consts::TAU).round();
    weapon.aim_yaw += turn.clamp(-step, step);
    weapon.aim_pitch += (pitch - weapon.aim_pitch).clamp(-step, step);
}

/// Where a vehicle's gun is pointing, as a view direction (for [`gun_shot`]).
pub fn turret_look(weapon: &VehicleWeapon) -> Look {
    Look { yaw: weapon.aim_yaw, pitch: weapon.aim_pitch }
}

/// How much more a direct hit does for where it lands: `hit` (world) on a vehicle at `pos` /
/// `rot`, from a shot travelling along `dir`. Into the back, or down onto the top, of a vehicle
/// with thinner armour there (the tank).
pub fn armor_factor(kind: Vehicle, pos: Vec3, rot: Quat, hit: Vec3, dir: Vec3) -> f32 {
    let spec = kind.spec();
    let inv = rot.inverse();
    let (at, dir) = (inv * (hit - pos), inv * dir);
    if at.z > spec.half.z - 0.05 && dir.z < 0.0 {
        spec.rear_armor
    } else if at.y > spec.half.y - 0.05 && dir.y < 0.0 {
        spec.top_armor
    } else {
        1.0
    }
}

/// The free seat to move to from `current`: the next one round that nobody's in.
pub fn next_seat(kind: Vehicle, current: Seat, taken: impl Fn(Seat) -> bool) -> Option<Seat> {
    let seats = kind.spec().seats;
    let at = seats.iter().position(|(s, _)| *s == current)?;
    (1..seats.len()).map(|i| seats[(at + i) % seats.len()].0).find(|s| !taken(*s))
}

/// Ticks between changing seats (1.5 s, so a lone pilot can't flick to the gunner's seat and back).
pub const SEAT_SWITCH_TICKS: u16 = 96;

/// Where the gunner in a [`Seat::Weapons`] seat looks from.
pub fn weapons_eye(vehicle_pos: Vec3, vehicle_rot: Quat) -> Vec3 {
    vehicle_pos + vehicle_rot * WEAPONS_SIGHT
}

/// `aim`, or as near to it as lies within `cone` radians of `axis`.
pub fn within_cone(axis: Vec3, aim: Vec3, cone: f32) -> Vec3 {
    let off = axis.angle_between(aim);
    if off <= cone {
        aim
    } else if cone <= 0.0 {
        axis
    } else {
        (Quat::IDENTITY.slerp(Quat::from_rotation_arc(axis, aim), cone / off) * axis).normalize()
    }
}

/// Origin and velocity of the next missile off a rack holding `left` (after this one), aimed
/// along `look` as far as the launch cone allows.
pub fn missile_shot(vehicle_pos: Vec3, vehicle_rot: Quat, look: &Look, left: u16) -> (Vec3, Vec3) {
    let dir = within_cone(vehicle_rot * Vec3::NEG_Z, look_direction(look), MISSILE_LAUNCH_CONE);
    let origin = vehicle_pos + vehicle_rot * MISSILE_PYLONS[left as usize % 2] + dir * 0.8;
    (origin, dir * ShotKind::WingMissile.spec().speed)
}

/// An overheating gun locks at this much heat...
pub const HEAT_MAX: u16 = 1000;
/// ...and loses this much a tick (so a lock lasts about 2.6s).
pub const HEAT_COOL: u16 = 6;

/// The Wasp's boost and dodge. Predicted (they change how it moves).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BikeState {
    /// Boost left (in units: [`BIKE_BOOST_USE`] a tick boosting, [`BIKE_BOOST_RECHARGE`] a tick
    /// back when not).
    pub boost: u16,
    /// Ticks until it can dodge again.
    pub dodge_cooldown: u16,
}

impl Default for BikeState {
    fn default() -> Self {
        Self { boost: BIKE_BOOST_MAX, dodge_cooldown: 0 }
    }
}

/// How high the Wasp rides over the ground (or water) on its cushion.
pub const BIKE_RIDE_HEIGHT: f32 = 1.5;
/// Going this fast (forwards), its lift holds it up at any height; slower, it sinks.
pub const BIKE_LIFT_SPEED: f32 = 26.0;
/// 5 s of boost, recharging at 65% of the rate it's used (8 s from empty).
pub const BIKE_BOOST_MAX: u16 = 6400;
pub const BIKE_BOOST_USE: u16 = 20;
pub const BIKE_BOOST_RECHARGE: u16 = 13;
/// A dodge: this much sideways speed, then a cooldown.
pub const BIKE_DODGE_SPEED: f32 = 10.0;
pub const BIKE_DODGE_TICKS: u16 = 80;
const BIKE_CUSHION_RANGE: f32 = 4.0;
const BIKE_CUSHION_STIFFNESS: f32 = 30.0;
const BIKE_CUSHION_DAMPING: f32 = 6.0;
/// Damping on vertical motion: heavy going down, so it sinks gently when slow; light going up.
const BIKE_SINK_DAMPING: f32 = 0.9;
const BIKE_CLIMB_DAMPING: f32 = 0.2;
const BIKE_AIR_BRAKE: f32 = 1.2;
/// How strongly, at speed, it carries its motion round to follow the nose (see `fly_bike`).
const BIKE_WING: f32 = 2.5;
/// How far the nose can point up or down.
const BIKE_MAX_PITCH: f32 = 0.7;
/// How hard it turns towards where you look, and how fast at most (rad/s).
const BIKE_TURN_GAIN: f32 = 5.0;
const BIKE_TURN_RATE: f32 = 3.2;
const BIKE_TURN_RESPONSE: f32 = 9.0;
/// How far it banks into a turn (radians per radian of heading still to turn).
const BIKE_BANK: f32 = 0.8;

/// On a player who is in a vehicle. Server-authoritative.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Seated {
    #[entities]
    pub vehicle: Entity,
    pub seat: Seat,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    /// Drives, and fires the vehicle's gun if it has one.
    Driver,
    /// Rides exposed and fires their own weapon.
    Gunner,
    /// Works one of the vehicle's weapons instead of their own: the gunship's missiles from its
    /// front seat ([`MissileRack`]), the buggy's deck gun ([`MountedGun`]).
    Weapons,
}

impl Seat {
    pub const ALL: [Seat; 3] = [Seat::Driver, Seat::Gunner, Seat::Weapons];

    /// Whether you can fire your own weapon from this seat.
    pub fn can_shoot(self) -> bool {
        self == Seat::Gunner
    }
}

// ---------------------------------------------------------------------------------------------
// Specs
// ---------------------------------------------------------------------------------------------

/// A vehicle-mounted gun.
#[derive(Clone, Copy, Debug)]
pub struct GunSpec {
    pub shot: ShotKind,
    /// Ticks between shots.
    pub interval: u16,
    /// Pivot (turret / nose) in vehicle space; shots leave `barrel` metres along the aim from it.
    pub pivot: Vec3,
    pub barrel: f32,
    /// Allowed aim pitch in world space (radians).
    pub min_pitch: f32,
    pub max_pitch: f32,
    /// Fixed forward (fires along the vehicle's nose, not the view): aim by pointing it.
    pub fixed: bool,
    /// Rounds it carries (0 = unlimited): rearm on a pad or from an engineer.
    pub magazine: u16,
    /// Heat each shot adds (0 = never overheats); see [`HEAT_MAX`].
    pub heat_per_shot: u16,
    /// Rounds leave up to this far off the aim (radians; 0 = dead straight). See [`with_spread`].
    pub spread: f32,
    /// How fast the gun swings round to where its crew is looking (radians a second; 0 = it's
    /// always there). See [`step_turret`].
    pub traverse: f32,
    /// For a `fixed` gun: how far off the nose (radians) it can point to follow the view.
    pub gimbal: f32,
    /// Radius (m) of the rail it runs round, for a gun on a ring mount: whoever works it stands in
    /// the middle, `ring` behind the `pivot`, and it's always in front of them (0 = it turns on
    /// the spot).
    pub ring: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct VehicleSpec {
    pub name: &'static str,
    pub half: Vec3,
    pub max_health: u16,
    pub density: f32,
    /// Hover pads on the underside (empty for aircraft).
    pub pads: &'static [Vec3],
    pub hover_rest: f32,
    pub engine: f32,
    pub boost: f32,
    pub reverse: f32,
    pub drag: f32,
    pub grip: f32,
    pub steer_rate: f32,
    /// Instant upward speed from Space (0 = can't hop).
    pub hop: f32,
    /// With a driver, it comes down no faster than this (m/s) once off the ground: the buggy's
    /// hover engines float it down after a hop (0 = it just falls).
    pub glide: f32,
    /// The seats it has (and where you sit: feet position in its frame).
    pub seats: &'static [(Seat, Vec3)],
    pub gun: Option<GunSpec>,
    /// A second gun the driver can switch to (2; back with 1): the tank's coaxial machine gun.
    pub coax: Option<GunSpec>,
    /// Speed above which it kills people it drives into.
    pub roadkill_speed: f32,
    /// How much of the damage aimed at its riders gets through (1 = all; the Wasp's fairing
    /// shields its rider from half). The vehicle being destroyed with you in it still kills.
    pub rider_damage: f32,
    /// A gun for whoever is in its [`Seat::Weapons`] seat (the buggy's deck gun): see [`MountedGun`].
    pub mount: Option<GunSpec>,
    /// Direct hits from behind, and from above, do this many times the damage (1 = no weak spot):
    /// see [`armor_factor`].
    pub rear_armor: f32,
    pub top_armor: f32,
}

const BUGGY_PADS: [Vec3; 4] = [
    Vec3::new(-0.95, -0.45, -1.65),
    Vec3::new(0.95, -0.45, -1.65),
    Vec3::new(-0.95, -0.45, 1.65),
    Vec3::new(0.95, -0.45, 1.65),
];
const TANK_PADS: [Vec3; 4] = [
    Vec3::new(-1.5, -0.75, -2.5),
    Vec3::new(1.5, -0.75, -2.5),
    Vec3::new(-1.5, -0.75, 2.5),
    Vec3::new(1.5, -0.75, 2.5),
];

pub const BUGGY_HALF: Vec3 = Vec3::new(1.1, 0.45, 1.9);
pub const BUGGY_MAX_HEALTH: u16 = 400;

impl Vehicle {
    pub const ALL: [Vehicle; 4] = [Vehicle::Buggy, Vehicle::Tank, Vehicle::Gunship, Vehicle::Bike];

    pub fn spec(self) -> VehicleSpec {
        match self {
            Vehicle::Buggy => VehicleSpec {
                name: "Buggy",
                half: BUGGY_HALF,
                max_health: BUGGY_MAX_HEALTH,
                // About 500 kg.
                density: 80.0,
                pads: &BUGGY_PADS,
                hover_rest: 1.0,
                engine: 20.0,
                boost: 32.0,
                reverse: 0.55,
                drag: 0.6,
                grip: 5.0,
                steer_rate: 2.2,
                // Over a wall or a one-storey building (about 6 m up), then float down.
                hop: 11.0,
                glide: 3.0,
                seats: const {
                    &[
                        // Sitting: feet down inside the chassis, head and shoulders above it.
                        (Seat::Driver, Vec3::new(-0.45, -0.55, -0.35)),
                        // Standing on the rear deck at its gun, more exposed.
                        (Seat::Weapons, Vec3::new(0.0, -0.1, 1.15)),
                    ]
                },
                gun: None,
                coax: None,
                roadkill_speed: 7.0,
                rider_damage: 1.0,
                // The gun on the rear deck, worked by whoever stands at it.
                mount: Some(GunSpec {
                    shot: ShotKind::Mounted,
                    // Like the tank's machine gun: bursts, or it overheats (about 4 s).
                    interval: 6,
                    pivot: Vec3::new(0.0, 1.15, 0.7),
                    barrel: 0.9,
                    min_pitch: -0.5,
                    max_pitch: 0.9,
                    fixed: false,
                    magazine: 0,
                    heat_per_shot: 60,
                    spread: 0.012,
                    traverse: 0.0,
                    gimbal: 0.0,
                    ring: 0.45,
                }),
                rear_armor: 1.0,
                top_armor: 1.0,
            },
            Vehicle::Tank => VehicleSpec {
                name: "Tank",
                // Low and wide: with the turret it stands 2.25 m.
                half: Vec3::new(1.7, 0.75, 2.8),
                max_health: 1500,
                // About 5 tonnes: it shoves buggies around.
                density: 180.0,
                pads: &TANK_PADS,
                hover_rest: 0.9,
                engine: 7.0,
                boost: 10.0,
                reverse: 0.6,
                drag: 0.5,
                grip: 8.0,
                steer_rate: 1.1,
                hop: 0.0,
                glide: 0.0,
                seats: const {
                    &[
                        // Inside the hull, fully protected.
                        (Seat::Driver, Vec3::new(0.0, -1.5, 0.4)),
                        // Head and shoulders out of the top hatch.
                        (Seat::Gunner, Vec3::new(0.8, 0.1, 1.2)),
                    ]
                },
                gun: Some(GunSpec {
                    shot: ShotKind::Shell,
                    // 2.5s reload.
                    interval: 160,
                    pivot: Vec3::new(0.0, 1.1, -0.2),
                    barrel: 3.8,
                    min_pitch: -0.25,
                    // About 49 degrees: up at the hilltops, the tower and the mast's lookout.
                    max_pitch: 0.85,
                    fixed: false,
                    // Then back to a pad, or an engineer, for more.
                    magazine: 12,
                    heat_per_shot: 0,
                    spread: 0.0,
                    traverse: 1.6,
                    gimbal: 0.0,
                    ring: 0.0,
                }),
                // The coaxial machine gun, beside the cannon and aimed with it: for infantry.
                coax: Some(GunSpec {
                    shot: ShotKind::Coax,
                    // ~10.7 rounds a second, a little scattered; it overheats after about 4 s of
                    // steady fire (then it's locked for ~2.5 s), so fire it in bursts.
                    interval: 6,
                    pivot: Vec3::new(0.0, 1.2, -0.2),
                    barrel: 2.4,
                    min_pitch: -0.25,
                    max_pitch: 0.85,
                    fixed: false,
                    magazine: 0,
                    heat_per_shot: 60,
                    spread: 0.012,
                    traverse: 1.6,
                    gimbal: 0.0,
                    ring: 0.0,
                }),
                roadkill_speed: 4.0,
                rider_damage: 1.0,
                mount: None,
                rear_armor: 1.75,
                top_armor: 1.4,
            },
            Vehicle::Gunship => VehicleSpec {
                name: "Gunship",
                half: Vec3::new(2.0, 0.8, 3.0),
                // Fragile enough that a few riflemen can bring it down.
                max_health: 500,
                density: 40.0,
                pads: &[],
                hover_rest: 0.0,
                engine: 22.0,
                boost: 30.0,
                reverse: 0.7,
                drag: 0.55,
                grip: 0.0,
                steer_rate: 0.0,
                hop: 0.0,
                glide: 0.0,
                seats: const {
                    &[
                        // A tandem cockpit: the pilot sits behind and above...
                        (Seat::Driver, Vec3::new(0.0, -0.75, -1.05)),
                        // ...the gunner, half a metre lower in the nose so the pilot sees over
                        // them, who fires the wing missiles. (Both low
                        // enough that the hull, not the crew, takes what's fired at it: only the
                        // pilot's head, under the taller canopy, shows above the collision box.)
                        (Seat::Weapons, Vec3::new(0.0, -1.25, -2.25)),
                    ]
                },
                gun: Some(GunSpec {
                    shot: ShotKind::Autocannon,
                    interval: 9,
                    pivot: Vec3::new(0.0, -0.7, -3.2),
                    barrel: 0.6,
                    min_pitch: -1.2,
                    max_pitch: 0.4,
                    fixed: false,
                    magazine: 0,
                    // Bursts: about 4s of steady fire (28 rounds) overheats it.
                    heat_per_shot: 90,
                    spread: 0.0,
                    traverse: 3.5,
                    gimbal: 0.0,
                    ring: 0.0,
                }),
                coax: None,
                roadkill_speed: 12.0,
                rider_damage: 1.0,
                mount: None,
                rear_armor: 1.0,
                top_armor: 1.0,
            },
            Vehicle::Bike => VehicleSpec {
                name: "Wasp",
                // A slim open hull for two, one behind the other.
                half: Vec3::new(0.55, 0.45, 1.8),
                // Light armour: a rocket (just), a tank shell plus a bit, or about 34 rifle hits.
                max_health: 400,
                // About 180 kg.
                density: 50.0,
                pads: &[],
                hover_rest: BIKE_RIDE_HEIGHT,
                // Top speed engine / drag: 40 m/s, 72 boosting.
                engine: 18.0,
                boost: 32.4,
                reverse: 0.0,
                drag: 0.45,
                // Low: it slides through turns.
                grip: 1.0,
                steer_rate: 2.0,
                hop: 0.0,
                glide: 0.0,
                seats: const {
                    &[
                        // Sitting down in the hull like in a canoe (the sitting pose has its
                        // hips 0.95 m above its origin), the rider in front...
                        (Seat::Driver, Vec3::new(0.0, -1.05, -0.4)),
                        // ...and a passenger behind, who fires their own weapon.
                        (Seat::Gunner, Vec3::new(0.0, -1.05, 0.8)),
                    ]
                },
                gun: Some(GunSpec {
                    shot: ShotKind::Pulse,
                    // 16 rounds a second.
                    interval: 4,
                    pivot: Vec3::new(0.0, -0.1, -1.7),
                    barrel: 0.3,
                    min_pitch: -1.0,
                    max_pitch: 1.0,
                    fixed: true,
                    magazine: 0,
                    // About 6 s of steady fire overheats it.
                    heat_per_shot: 34,
                    // A little scatter, so a fast, twitchy bike can still land its rounds.
                    spread: 0.014,
                    traverse: 0.0,
                    // It follows the crosshair a few degrees off the nose, so small corrections
                    // don't mean swinging the whole craft round.
                    gimbal: 0.14,
                    ring: 0.0,
                }),
                coax: None,
                roadkill_speed: 10.0,
                rider_damage: 0.5,
                mount: None,
                rear_armor: 1.0,
                top_armor: 1.0,
            },
        }
    }

    /// Whether it has this seat (the gunship and the buggy have a [`Seat::Weapons`], the tank and the Wasp a
    /// [`Seat::Gunner`]).
    pub fn has_seat(self, seat: Seat) -> bool {
        self.spec().seats.iter().any(|(s, _)| *s == seat)
    }

    /// Whether whoever is in this seat is sitting down (their hitbox is then just the upper body:
    /// see `weapon::player_hit_in`), not standing.
    pub fn seat_sits(self, seat: Seat) -> bool {
        matches!((self, seat), (Vehicle::Buggy | Vehicle::Gunship, Seat::Driver) | (Vehicle::Bike, _) | (Vehicle::Gunship, Seat::Weapons))
    }

    /// Half the size of its collision box.
    pub fn half(self) -> Vec3 {
        self.spec().half
    }

    pub fn max_health(self) -> u16 {
        self.spec().max_health
    }

    pub fn is_aircraft(self) -> bool {
        self.spec().pads.is_empty()
    }

    /// Feet position for a seat, in the vehicle's local space (forward is -Z).
    pub fn seat_local_feet(self, seat: Seat) -> Vec3 {
        self.spec().seats.iter().find(|(s, _)| *s == seat).map_or(Vec3::ZERO, |(_, p)| *p)
    }
}

/// Seconds before a destroyed vehicle reappears at its spawn.
pub const VEHICLE_RESPAWN_SECS: f32 = 12.0;
/// How close (from the vehicle's centre, horizontally, beyond its own size) you need to be to get in.
pub const ENTER_RANGE: f32 = 3.2;

const HOVER_RAY: f32 = 2.2;
/// Per pad, as acceleration (m/s² per metre of compression) so it's independent of mass. Four of
/// them hold up 9.81 m/s² of gravity at ~0.3m of compression.
const HOVER_STIFFNESS: f32 = 8.0;
const HOVER_DAMPING: f32 = 2.2;
/// Unattended ground vehicles slide to a stop.
const PARKED_BRAKE: f32 = 2.5;
/// Gravity (Avian's default), and how much of it a gliding buggy holds up, and how hard it
/// brakes a fall faster than its `glide` speed.
const GRAVITY: f32 = 9.81;
const GLIDE_HOLD: f32 = 0.8;
const GLIDE_CATCH: f32 = 15.0;
const STEER_RESPONSE: f32 = 9.0;
const UPRIGHT_STRENGTH: f32 = 22.0;
const UPRIGHT_DAMPING: f32 = 5.0;

/// Gunship flight.
const LIFT_ACCEL: f32 = 15.0;
const CLIMB_DAMPING: f32 = 1.5;
const YAW_RESPONSE: f32 = 5.0;
const YAW_DAMPING: f32 = 3.5;
/// How far it banks/pitches into its acceleration.
const TILT_FACTOR: f32 = 0.05;
/// Aircraft are pushed back down above this height.
pub const CEILING: f32 = 70.0;

// ---------------------------------------------------------------------------------------------
// Setup
// ---------------------------------------------------------------------------------------------

/// The physics components a vehicle needs, on both server and client.
pub fn vehicle_physics(kind: Vehicle) -> impl Bundle {
    let s = kind.spec();
    (
        Collider::cuboid(s.half.x * 2.0, s.half.y * 2.0, s.half.z * 2.0),
        ColliderDensity(s.density),
        LinearDamping(0.05),
        AngularDamping(1.5),
        Friction::new(0.3),
        Restitution::new(0.1),
        VehicleWeapon::full(kind),
    )
}

/// Static colliders for the level (so vehicles can hit blocks), the ground, and invisible walls
/// around the arena so vehicles (including aircraft) can't leave it. Spawned identically on
/// server and client.
pub fn spawn_level_colliders(mut commands: Commands) {
    for (i, block) in level_blocks().iter().enumerate() {
        let size = block.half_size * 2.0;
        commands.spawn((
            Name::new("LevelBlock"),
            LevelBlock(i),
            RigidBody::Static,
            Collider::cuboid(size.x, size.y, size.z),
            Position(block.center),
        ));
    }
    let (ground, ground_pos) = crate::terrain::collider();
    commands.spawn((Name::new("Ground"), RigidBody::Static, ground, Position(ground_pos)));
    let h = 400.0;
    #[allow(non_snake_case)]
    let ARENA_HALF = crate::map::arena_half();
    for (center, size) in [
        (Vec3::new(ARENA_HALF + 1.0, h / 2.0, 0.0), Vec3::new(2.0, h, ARENA_HALF * 2.0 + 4.0)),
        (Vec3::new(-ARENA_HALF - 1.0, h / 2.0, 0.0), Vec3::new(2.0, h, ARENA_HALF * 2.0 + 4.0)),
        (Vec3::new(0.0, h / 2.0, ARENA_HALF + 1.0), Vec3::new(ARENA_HALF * 2.0 + 4.0, h, 2.0)),
        (Vec3::new(0.0, h / 2.0, -ARENA_HALF - 1.0), Vec3::new(ARENA_HALF * 2.0 + 4.0, h, 2.0)),
    ] {
        commands.spawn((Name::new("ArenaWall"), RigidBody::Static, Collider::cuboid(size.x, size.y, size.z), Position(center)));
    }
}

/// A level block's collider: its index into `level_blocks()`.
#[derive(Component)]
pub struct LevelBlock(pub usize);

/// Switch off the colliders of blocks that have been blown up (and back on for a new round).
pub fn sync_level_colliders(
    rubble: Query<&crate::level::Rubble, Changed<crate::level::Rubble>>,
    blocks: Query<(Entity, &LevelBlock, Has<ColliderDisabled>)>,
    mut commands: Commands,
) {
    let Some(rubble) = rubble.iter().next() else {
        return;
    };
    for (e, block, disabled) in &blocks {
        match (rubble.is_destroyed(block.0), disabled) {
            (true, false) => {
                commands.entity(e).insert(ColliderDisabled);
            }
            (false, true) => {
                commands.entity(e).remove::<ColliderDisabled>();
            }
            _ => {}
        }
    }
}

/// Where vehicles start (and respawn): kind, position (centre), yaw (0 faces -Z, -pi/2 faces +X).
/// Each base has a buggy, a tank and a gunship facing the enemy; two neutral buggies sit out on
/// the flanks.
pub fn vehicle_spawns() -> Vec<(Vehicle, Vec3, f32)> {
    vehicle_spawns_in(crate::map::map(), crate::terrain::grid())
}

pub fn vehicle_spawns_in(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> Vec<(Vehicle, Vec3, f32)> {
    m.vehicles
        .iter()
        .map(|v| {
            let pos = Vec3::new(v.x, grid.height(v.x, v.z) + v.kind.half().y + 0.3, v.z);
            (v.kind, pos, v.yaw.to_radians())
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Simulation
// ---------------------------------------------------------------------------------------------

/// Apply hover, engine and steering forces (or flight forces) to every vehicle this peer
/// simulates: all of them on the server (`Replicate`), only the one being driven on a client
/// (`Predicted`).
pub fn drive_vehicles(
    spatial: SpatialQuery,
    mut vehicles: Query<(Entity, &Vehicle, Forces, Option<&mut BikeState>), Or<(With<Replicate>, With<Predicted>)>>,
    drivers: Query<(&Seated, &ActionState<PlayerInput>)>,
) {
    for (entity, kind, mut forces, bike) in &mut vehicles {
        let input = drivers
            .iter()
            .find(|(s, _)| s.vehicle == entity && s.seat == Seat::Driver)
            .map(|(_, a)| &a.0);
        if let Some(mut bike) = bike {
            fly_bike(entity, &kind.spec(), &mut forces, input, &mut bike, &spatial);
        } else if kind.is_aircraft() {
            fly(&kind.spec(), &mut forces, input);
        } else {
            drive(entity, &kind.spec(), &mut forces, input, &spatial);
        }
    }
}

/// Twist towards `target_up`, and damp any tumbling.
fn upright(forces: &mut ForcesItem, target_up: Vec3) {
    let rot: Quat = forces.rotation();
    let ang = forces.angular_velocity();
    let tilt = (rot * Vec3::Y).cross(target_up);
    let tumble = ang - Vec3::Y * ang.y;
    forces.apply_angular_acceleration(tilt * UPRIGHT_STRENGTH - tumble * UPRIGHT_DAMPING);
}

fn drive(entity: Entity, s: &VehicleSpec, forces: &mut ForcesItem, input: Option<&PlayerInput>, spatial: &SpatialQuery) {
    let rot: Quat = forces.rotation();
    let pos = forces.position();
    let vel = forces.linear_velocity();

    // Hover pads: a damped spring per corner, pushing straight up.
    let filter = SpatialQueryFilter::from_excluded_entities([entity]);
    let (mut contacts, mut pushing) = (0, 0);
    for pad in s.pads {
        let p = pos + rot * *pad;
        // Hover pads push off the ground, or off water (so hover vehicles skim across it).
        let ground = spatial.cast_ray(p, Dir3::NEG_Y, HOVER_RAY, true, &filter).map(|hit| hit.distance);
        let water = crate::terrain::water_level(p.x, p.z).map(|w| p.y - w).filter(|d| (-3.0..=HOVER_RAY).contains(d));
        let Some(distance) = [ground, water].into_iter().flatten().min_by(f32::total_cmp) else {
            continue;
        };
        contacts += 1;
        let compression = s.hover_rest - distance;
        if compression <= 0.0 {
            continue;
        }
        pushing += 1;
        let point_vel = forces.velocity_at_point(p).y;
        let accel = (HOVER_STIFFNESS * compression - HOVER_DAMPING * point_vel).clamp(0.0, 60.0);
        forces.apply_linear_acceleration_at_point(Vec3::Y * accel, p);
    }
    let grounded = contacts >= 2;

    upright(forces, Vec3::Y);
    // With a driver, the hover engines slow a fall until the pads take its weight: most of
    // gravity held up on the way down, and no faster than `glide`.
    if s.glide > 0.0 && input.is_some() && pushing == 0 && vel.y < 0.0 {
        let hold = GRAVITY * GLIDE_HOLD + ((-s.glide - vel.y) * GLIDE_CATCH).max(0.0);
        forces.apply_linear_acceleration(Vec3::Y * hold);
    }
    if !grounded {
        return; // No control in the air.
    }

    let ang = forces.angular_velocity();
    let forward = (rot * Vec3::NEG_Z).with_y(0.0).normalize_or(Vec3::NEG_Z);
    let right = (rot * Vec3::X).with_y(0.0).normalize_or(Vec3::X);
    let flat_vel = vel.with_y(0.0);
    let forward_speed = flat_vel.dot(forward);

    // Kill most sideways sliding, like tyres (or tracks) would.
    forces.apply_linear_acceleration(-right * flat_vel.dot(right) * s.grip);

    let Some(input) = input else {
        forces.apply_linear_acceleration(-flat_vel * PARKED_BRAKE);
        forces.apply_angular_acceleration(Vec3::Y * -ang.y * STEER_RESPONSE);
        return;
    };

    let throttle = input.forward as f32;
    let engine = if input.sprint && throttle > 0.0 { s.boost } else { s.engine };
    let engine = if throttle < 0.0 { engine * s.reverse } else { engine };
    forces.apply_linear_acceleration(forward * throttle * engine - flat_vel * s.drag);

    // Steering: A/D turn left/right. Reversing flips it, like a car.
    let dir = if forward_speed < -1.0 { -1.0 } else { 1.0 };
    let target_yaw_rate = -(input.strafe as f32) * s.steer_rate * dir;
    forces.apply_angular_acceleration(Vec3::Y * (target_yaw_rate - ang.y) * STEER_RESPONSE);

    // Hop: only with all pads down, so holding Space doesn't fly.
    if s.hop > 0.0 && input.jump && contacts == s.pads.len() && vel.y < 1.0 {
        *forces.linear_velocity_mut() += Vec3::Y * s.hop;
    }
}

/// VTOL flight: with a pilot, the engines cancel gravity; W/S/A/D thrust horizontally relative to
/// where the pilot is looking, Space climbs, Shift descends, and the gunship turns to face the
/// view. Without a pilot the engines are off and it falls.
fn fly(s: &VehicleSpec, forces: &mut ForcesItem, input: Option<&PlayerInput>) {
    let pos = forces.position();
    let vel = forces.linear_velocity();
    let ang = forces.angular_velocity();
    let rot: Quat = forces.rotation();
    let Some(input) = input else {
        upright(forces, Vec3::Y);
        return;
    };

    // Hold altitude; climb/descend on Space/Shift, with damping so it settles.
    let climb = (input.jump as i8 - input.sprint as i8) as f32;
    let ceiling = if pos.y > CEILING { -(pos.y - CEILING) * 2.0 } else { 0.0 };
    // Damp vertical motion harder when not climbing, so it settles into a hover crisply.
    let damping = if climb == 0.0 { CLIMB_DAMPING * 2.0 } else { CLIMB_DAMPING };
    let vertical = 9.81 + climb * LIFT_ACCEL - vel.y * damping + ceiling;

    // Thrust relative to the view's heading.
    let heading = Quat::from_rotation_y(input.look.yaw);
    let wish = heading * Vec3::new(input.strafe as f32, 0.0, -(input.forward as f32));
    let wish = wish.normalize_or_zero() * if input.forward < 0 { s.engine * s.reverse } else { s.engine };
    let horizontal = wish - vel.with_y(0.0) * s.drag;
    forces.apply_linear_acceleration(horizontal + Vec3::Y * vertical);

    // Turn to face the view direction.
    let yaw_error = (input.look.yaw - yaw_of(rot) + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU)
        - core::f32::consts::PI;
    forces.apply_angular_acceleration(Vec3::Y * (yaw_error * YAW_RESPONSE - ang.y * YAW_DAMPING));

    // Lean into the acceleration.
    upright(forces, (Vec3::Y + horizontal * TILT_FACTOR).normalize());
}

/// The Wasp. It skims on a cushion about [`BIKE_RIDE_HEIGHT`] over the ground or water, at any
/// speed; above that it's held up only by going fast (full lift at [`BIKE_LIFT_SPEED`]), so to go
/// high you have to keep your speed up, and when you slow down it sinks back (gently). W throttles
/// along the nose, S is an air brake, the nose follows your view (at a limited rate, banking into
/// turns), Space boosts while the boost lasts, and A/D dodge sideways. It doesn't grip much
/// sideways, so it slides through turns. Without a rider it settles on its cushion.
fn fly_bike(
    entity: Entity,
    s: &VehicleSpec,
    forces: &mut ForcesItem,
    input: Option<&PlayerInput>,
    state: &mut BikeState,
    spatial: &SpatialQuery,
) {
    let pos = forces.position();
    let vel = forces.linear_velocity();
    let rot: Quat = forces.rotation();
    let ang = forces.angular_velocity();
    let filter = SpatialQueryFilter::from_excluded_entities([entity]);
    let mut accel = Vec3::ZERO;

    // The cushion: a damped spring off whatever's below (ground, a roof, water).
    let ground = spatial.cast_ray(pos, Dir3::NEG_Y, BIKE_CUSHION_RANGE, true, &filter).map(|hit| hit.distance);
    let water = crate::terrain::water_level(pos.x, pos.z).map(|w| pos.y - w).filter(|d| (-2.0..=BIKE_CUSHION_RANGE).contains(d));
    if let Some(h) = [ground, water].into_iter().flatten().min_by(f32::total_cmp)
        && h < s.hover_rest
    {
        accel.y += (s.hover_rest - h) * BIKE_CUSHION_STIFFNESS - vel.y * BIKE_CUSHION_DAMPING;
    }
    accel.y -= vel.y * if vel.y < 0.0 { BIKE_SINK_DAMPING } else { BIKE_CLIMB_DAMPING };
    if pos.y > CEILING {
        accel.y -= (pos.y - CEILING) * 2.0;
    }
    state.dodge_cooldown = state.dodge_cooldown.saturating_sub(1);

    let Some(input) = input else {
        // Parked: brake to a stop and level out on the cushion.
        accel -= vel.with_y(0.0) * BIKE_AIR_BRAKE * 2.0;
        forces.apply_linear_acceleration(accel);
        upright(forces, Vec3::Y);
        forces.apply_angular_acceleration(Vec3::Y * -ang.y * 4.0);
        state.boost = (state.boost + BIKE_BOOST_RECHARGE).min(BIKE_BOOST_MAX);
        return;
    };

    let forward = rot * Vec3::NEG_Z;
    let right = rot * Vec3::X;
    // Lift from going forwards, cancelling gravity at full speed. At speed it also flies like it
    // has wings: motion across its deck is turned along the nose, so pulling up swaps speed for
    // height (and banking helps it turn). Slow, there's none of that, and it sinks.
    let along = vel.dot(forward.with_y(0.0).normalize_or_zero()).max(0.0);
    let lift = (along / BIKE_LIFT_SPEED).powi(2).min(1.0);
    accel.y += 9.81 * lift;
    let up = rot * Vec3::Y;
    let wing = -up * vel.dot(up) * BIKE_WING * lift;

    // Throttle along the nose (so pointing it up climbs), boosting while it lasts (it recharges
    // more slowly than it's used).
    let boosting = input.jump && input.forward > 0 && state.boost >= BIKE_BOOST_USE;
    if boosting {
        state.boost -= BIKE_BOOST_USE;
    } else if !input.jump {
        state.boost = (state.boost + BIKE_BOOST_RECHARGE).min(BIKE_BOOST_MAX);
    }
    let thrust = if input.forward > 0 { if boosting { s.boost } else { s.engine } } else { 0.0 };
    accel += forward * thrust - vel * s.drag;
    if input.forward < 0 {
        accel -= vel * BIKE_AIR_BRAKE;
    }
    // Little sideways grip: it slides through turns.
    let grip = -right.with_y(0.0) * vel.dot(right.with_y(0.0)) * s.grip;
    // The wing and the grip swing its motion round towards the nose without bleeding off speed
    // (as a braking force they'd slow it in every turn): the velocity is turned by them this tick
    // and then set back to the speed it had.
    let speed = vel.length();
    if speed > 1.0 {
        let turned = (vel + (wing + grip) * crate::movement::DT).normalize_or(vel / speed) * speed;
        *forces.linear_velocity_mut() = turned;
    }
    forces.apply_linear_acceleration(accel);

    // Dodge: a sideways shove, then a cooldown.
    if input.strafe != 0 && state.dodge_cooldown == 0 {
        state.dodge_cooldown = BIKE_DODGE_TICKS;
        *forces.linear_velocity_mut() += right.with_y(0.0).normalize_or_zero() * (input.strafe as f32 * BIKE_DODGE_SPEED);
    }

    // Steer: the heading turns towards the view at a limited rate (about the vertical, so a big
    // turn never tips the nose), while the nose pitches to match the view and the bike banks into
    // the turn.
    let heading = yaw_of(rot);
    let yaw_error = (input.look.yaw - heading + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU) - core::f32::consts::PI;
    let yaw_rate = (yaw_error * BIKE_TURN_GAIN).clamp(-BIKE_TURN_RATE, BIKE_TURN_RATE);
    // Lean into the turn (a positive roll leans left, the way a positive yaw turns). Leaning tilts
    // the "wing", which pulls it round into the turn while the tail slides out.
    let bank = (yaw_error * BIKE_BANK).clamp(-0.8, 0.8);
    let pitch = input.look.pitch.clamp(-BIKE_MAX_PITCH, BIKE_MAX_PITCH);
    // Pitch and bank: the small rotation from here to the wanted attitude at the current heading.
    let attitude = Quat::from_euler(EulerRot::YXZ, heading, pitch, bank);
    let (axis, mut angle) = (attitude * rot.inverse()).to_axis_angle();
    if angle > core::f32::consts::PI {
        angle -= core::f32::consts::TAU;
    }
    let tilt = (axis * angle * BIKE_TURN_GAIN * 1.5).with_y(0.0).clamp_length_max(BIKE_TURN_RATE);
    let target = tilt + Vec3::Y * yaw_rate;
    forces.apply_angular_acceleration((target - ang) * BIKE_TURN_RESPONSE);
}

/// The gun the driver has selected: the main one, or the coaxial machine gun.
pub fn active_gun(kind: Vehicle, weapon: &VehicleWeapon) -> Option<GunSpec> {
    let spec = kind.spec();
    if weapon.coax_active { spec.coax.or(spec.gun) } else { spec.gun }
}

/// Advance a vehicle's guns by one tick, switching between them as `slot` asks (1 the main gun,
/// 2 the coaxial one, 0 no change). Returns `true` if the selected one fires.
pub fn step_vehicle_gun(kind: Vehicle, weapon: &mut VehicleWeapon, fire: bool, slot: u8) -> bool {
    weapon.cooldown = weapon.cooldown.saturating_sub(1);
    weapon.coax_cooldown = weapon.coax_cooldown.saturating_sub(1);
    weapon.heat = weapon.heat.saturating_sub(HEAT_COOL);
    if weapon.heat == 0 {
        weapon.overheated = false;
    }
    let spec = kind.spec();
    match slot {
        1 => weapon.coax_active = false,
        2 => weapon.coax_active = spec.coax.is_some(),
        _ => {}
    }
    if weapon.coax_active
        && let Some(coax) = spec.coax
    {
        if !fire || weapon.coax_cooldown > 0 || weapon.overheated {
            return false;
        }
        weapon.coax_cooldown = coax.interval;
        weapon.heat = (weapon.heat + coax.heat_per_shot).min(HEAT_MAX);
        weapon.overheated = weapon.heat == HEAT_MAX;
        return true;
    }
    let Some(gun) = spec.gun else {
        return false;
    };
    let loaded = gun.magazine == 0 || weapon.ammo > 0;
    if !fire || weapon.cooldown > 0 || weapon.overheated || !loaded {
        return false;
    }
    weapon.cooldown = gun.interval;
    if gun.magazine > 0 {
        weapon.ammo -= 1;
    }
    if gun.heat_per_shot > 0 {
        weapon.heat = (weapon.heat + gun.heat_per_shot).min(HEAT_MAX);
        weapon.overheated = weapon.heat == HEAT_MAX;
    }
    true
}

/// Where a vehicle gun is aiming: the driver's view, with the pitch clamped to the gun's range.
pub fn gun_aim(gun: &GunSpec, look: &Look) -> Vec3 {
    look_direction(&Look { yaw: look.yaw, pitch: look.pitch.clamp(gun.min_pitch, gun.max_pitch) })
}

impl GunSpec {
    /// Where the gun's pivot is on the vehicle when it's aiming along `dir` (both in the hull's
    /// frame): its `pivot`, carried round the ring if it's on one.
    pub fn pivot_towards(&self, dir: Vec3) -> Vec3 {
        let ahead = dir.with_y(0.0).normalize_or(Vec3::NEG_Z);
        self.pivot + (Vec3::Z + ahead) * self.ring
    }
}

/// Scatter a shot's direction by up to `gun.spread`, picked from the tick it's fired on (not true
/// randomness), so the shooter's own client draws its tracers where the server's rounds really go.
pub fn with_spread(gun: &GunSpec, dir: Vec3, tick: u32) -> Vec3 {
    if gun.spread <= 0.0 {
        return dir;
    }
    let pick = |salt: u32| {
        let mut x = tick.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
        x ^= x >> 15;
        x = x.wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 12;
        x = x.wrapping_mul(0x297A_2D39);
        x ^= x >> 15;
        x as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let (u, v) = dir.any_orthonormal_pair();
    (dir + (u * pick(1) + v * pick(2)) * gun.spread).normalize()
}

/// Origin and velocity of a shot from a vehicle's gun, fired on `tick` (for its spread).
pub fn vehicle_shot_on(kind: Vehicle, pos: Vec3, rot: Quat, look: &Look, tick: u32) -> Option<(ShotKind, Vec3, Vec3)> {
    let gun = kind.spec().gun?;
    let (shot, origin, vel) = vehicle_shot(kind, pos, rot, look)?;
    Some((shot, origin, with_spread(&gun, vel.normalize(), tick) * vel.length()))
}

/// Origin and velocity of a shot from a vehicle's (main) gun.
pub fn vehicle_shot(kind: Vehicle, pos: Vec3, rot: Quat, look: &Look) -> Option<(ShotKind, Vec3, Vec3)> {
    Some(gun_shot(&kind.spec().gun?, pos, rot, look))
}

/// Origin and velocity of a shot from one of a vehicle's guns.
pub fn gun_shot(gun: &GunSpec, pos: Vec3, rot: Quat, look: &Look) -> (ShotKind, Vec3, Vec3) {
    let dir = if gun.fixed { within_cone(rot * Vec3::NEG_Z, look_direction(look), gun.gimbal) } else { gun_aim(gun, look) };
    let origin = pos + rot * gun.pivot_towards(rot.inverse() * dir) + dir * gun.barrel;
    (gun.shot, origin, dir * gun.shot.spec().speed)
}

/// Like [`gun_shot`], fired on `tick` (for its spread).
pub fn gun_shot_on(gun: &GunSpec, pos: Vec3, rot: Quat, look: &Look, tick: u32) -> (ShotKind, Vec3, Vec3) {
    let (shot, origin, vel) = gun_shot(gun, pos, rot, look);
    (shot, origin, with_spread(gun, vel.normalize(), tick) * vel.length())
}

// ---------------------------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------------------------

/// World-space feet position for a seat.
pub fn seat_feet(kind: Vehicle, vehicle_pos: Vec3, vehicle_rot: Quat, seat: Seat) -> Vec3 {
    vehicle_pos + vehicle_rot * kind.seat_local_feet(seat)
}

pub fn seat_eye(kind: Vehicle, vehicle_pos: Vec3, vehicle_rot: Quat, seat: Seat) -> Vec3 {
    seat_feet(kind, vehicle_pos, vehicle_rot, seat) + vehicle_rot * Vec3::Y * EYE_HEIGHT
}

/// Yaw of a rotation around +Y, with 0 facing -Z.
pub fn yaw_of(rot: Quat) -> f32 {
    let f = rot * Vec3::NEG_Z;
    (-f.x).atan2(-f.z)
}

/// Where the segment `a -> b` first hits a vehicle's box, as a fraction along it.
pub fn vehicle_hit(kind: Vehicle, a: Vec3, b: Vec3, pos: Vec3, rot: Quat) -> Option<f32> {
    let inv = rot.inverse();
    Aabb::new(Vec3::ZERO, kind.half()).segment_hit(inv * (a - pos), inv * (b - pos))
}

/// A vehicle, as the character controller sees it: a box that only yaws, so its roof is a flat
/// platform you can stand on, plus its motion so you're carried along when you do.
#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub center: Vec3,
    pub yaw: Quat,
    pub half: Vec3,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
}

impl Obstacle {
    pub fn new(half: Vec3, pos: Vec3, rot: Quat, velocity: Vec3, angular_velocity: Vec3) -> Self {
        Self { center: pos, yaw: Quat::from_rotation_y(yaw_of(rot)), half, velocity, angular_velocity }
    }

    pub fn to_local(&self, p: Vec3) -> Vec3 {
        self.yaw.inverse() * (p - self.center)
    }

    pub fn velocity_at(&self, p: Vec3) -> Vec3 {
        self.velocity + self.angular_velocity.cross(p - self.center)
    }

    pub fn top(&self) -> f32 {
        self.center.y + self.half.y
    }
}

pub fn vehicle_obstacles<'a>(
    vehicles: impl Iterator<Item = (&'a Vehicle, &'a Position, &'a Rotation, &'a LinearVelocity, &'a AngularVelocity)>,
) -> Vec<Obstacle> {
    vehicles.map(|(k, p, r, v, w)| Obstacle::new(k.half(), p.0, r.0, v.0, w.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fire_for(kind: Vehicle, w: &mut VehicleWeapon, ticks: u32) -> u32 {
        (0..ticks).map(|_| step_vehicle_gun(kind, w, true, 0) as u32).sum()
    }

    #[test]
    fn a_ring_mounted_gun_stays_in_front_of_its_gunner() {
        let spec = Vehicle::Buggy.spec();
        let gun = spec.mount.unwrap();
        let (_, feet) = *spec.seats.iter().find(|(s, _)| *s == Seat::Weapons).unwrap();
        // Straight ahead (and with nothing to go by, straight up) it's where the spec says.
        assert!(gun.pivot_towards(Vec3::NEG_Z).distance(gun.pivot) < 1e-5);
        assert!(gun.pivot_towards(Vec3::Y).distance(gun.pivot) < 1e-5);
        for dir in [Vec3::NEG_Z, Vec3::X, Vec3::Z, Vec3::new(-1.0, 0.7, 0.4)] {
            let from_gunner = gun.pivot_towards(dir) - feet;
            let ahead = dir.with_y(0.0).normalize();
            assert!((from_gunner.with_y(0.0) - ahead * gun.ring).length() < 1e-4, "aiming {dir}: {from_gunner}");
            assert_eq!(gun.pivot_towards(dir).y, gun.pivot.y);
        }
        // Guns that turn on the spot don't move.
        let tank = Vehicle::Tank.spec().gun.unwrap();
        assert_eq!(tank.pivot_towards(Vec3::X), tank.pivot);
    }

    #[test]
    fn missiles_go_one_per_pull_until_the_racks_are_empty() {
        let mut rack = MissileRack::for_vehicle(Vehicle::Gunship).unwrap();
        assert!(MissileRack::for_vehicle(Vehicle::Tank).is_none());
        // Held down: just the one.
        assert_eq!((0..400).filter(|_| rack.step(true)).count(), 1);
        // Pulled again and again (faster than they can leave): the rest, spaced out.
        let mut fired = 0;
        for tick in 0..(MISSILE_INTERVAL as u32 * 2 * MISSILE_RACK as u32) {
            fired += rack.step(tick % 2 == 0) as u16;
        }
        assert_eq!(fired, MISSILE_RACK - 1);
        assert_eq!(rack.ammo, 0);
        assert!(rack.rearm(2) && rack.ammo == 2);
        assert!(rack.rearm(99) && rack.ammo == MISSILE_RACK);
        assert!(!rack.rearm(1));
    }

    #[test]
    fn a_missile_leaves_within_the_launch_cone() {
        let (pos, rot) = (Vec3::new(3.0, 20.0, -4.0), Quat::from_rotation_y(0.7));
        let nose = rot * Vec3::NEG_Z;
        // Looking ahead: where you look.
        let ahead = Look { yaw: 0.9, pitch: -0.2 };
        let (_, vel) = missile_shot(pos, rot, &ahead, 0);
        assert!(vel.normalize().dot(look_direction(&ahead)) > 0.999);
        // Looking behind: as far round as the cone allows, never back through the aircraft.
        let behind = Look { yaw: 0.7 + 3.0, pitch: 0.0 };
        let (_, vel) = missile_shot(pos, rot, &behind, 1);
        assert!((nose.angle_between(vel) - MISSILE_LAUNCH_CONE).abs() < 1e-3);
    }

    #[test]
    fn the_tank_runs_out_of_shells_until_rearmed() {
        let mut w = VehicleWeapon::full(Vehicle::Tank);
        assert_eq!(fire_for(Vehicle::Tank, &mut w, 160 * 20), 12);
        assert!(w.needs_ammo(Vehicle::Tank));
        assert!(w.rearm(Vehicle::Tank, 2));
        assert_eq!(fire_for(Vehicle::Tank, &mut w, 160 * 5), 2);
        assert!(w.rearm(Vehicle::Tank, 99));
        assert_eq!(w.ammo, 12);
        assert!(!w.rearm(Vehicle::Tank, 1));
    }

    #[test]
    fn the_autocannon_overheats_and_cools_down() {
        let mut w = VehicleWeapon::full(Vehicle::Gunship);
        // Holding the trigger: a few seconds of fire, then a lockout.
        let mut first = 0;
        while !w.overheated {
            first += step_vehicle_gun(Vehicle::Gunship, &mut w, true, 0) as u32;
        }
        assert!((24..=34).contains(&first), "{first} rounds before overheating");
        let mut locked = 0;
        while !step_vehicle_gun(Vehicle::Gunship, &mut w, true, 0) {
            locked += 1;
        }
        assert!((64 * 2..64 * 4).contains(&locked), "locked for {locked} ticks");
        // Short bursts with pauses never overheat.
        let mut w = VehicleWeapon::full(Vehicle::Gunship);
        for _ in 0..20 {
            fire_for(Vehicle::Gunship, &mut w, 64);
            for _ in 0..64 {
                step_vehicle_gun(Vehicle::Gunship, &mut w, false, 0);
            }
        }
        assert!(!w.overheated);
    }
}

#[cfg(test)]
mod spread_tests {
    use super::*;

    #[test]
    fn spread_stays_in_its_cone_varies_by_tick_and_repeats_for_the_same_tick() {
        let gun = Vehicle::Bike.spec().gun.unwrap();
        let aim = Vec3::new(0.3, -0.1, -1.0).normalize();
        let dirs: Vec<Vec3> = (0..200).map(|t| with_spread(&gun, aim, t)).collect();
        // Within the cone (the offset is up to `spread` on each of two axes).
        let widest = dirs.iter().map(|d| d.angle_between(aim)).fold(0.0f32, f32::max);
        assert!(widest <= gun.spread * 1.5 && widest > gun.spread * 0.5, "{widest}");
        // Different ticks, different directions; the same tick, the same one.
        assert!(dirs.windows(2).all(|w| w[0] != w[1]));
        assert_eq!(with_spread(&gun, aim, 1234), with_spread(&gun, aim, 1234));
        // Guns without spread fire dead straight.
        let tank = Vehicle::Tank.spec().gun.unwrap();
        assert_eq!(with_spread(&tank, aim, 7), aim);
    }
}

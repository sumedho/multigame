//! The network protocol: replicated components and player inputs.

use bevy::ecs::entity::MapEntities;
use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------------------------

#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayerId(pub PeerId);

#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayerColor(pub Color);

/// A player's display name: what the client asked for (see [`sanitize_name`]), or a bot's callsign.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PlayerName(pub String);

pub const MAX_NAME_LEN: usize = 16;

/// Clean up a requested name: printable ASCII only (the HUD font has nothing else), runs of spaces
/// collapsed, trimmed and cut to [`MAX_NAME_LEN`]. `None` if nothing is left.
pub fn sanitize_name(raw: &str) -> Option<String> {
    let mut out = String::new();
    for c in raw.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if !(c.is_ascii_graphic() || c == ' ') || (c == ' ' && (out.is_empty() || out.ends_with(' '))) {
            continue;
        }
        if out.len() == MAX_NAME_LEN {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end().to_string();
    (!out.is_empty()).then_some(out)
}

/// Feet position in world space.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, Reflect, Deref, DerefMut)]
pub struct Position(pub Vec3);

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, Reflect, Deref, DerefMut)]
pub struct Velocity(pub Vec3);

/// Where the player is looking. Yaw around +Y, pitch around local +X (radians).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Look {
    pub yaw: f32,
    pub pitch: f32,
}

/// Lightyear compares predicted vs. server state with `PartialEq` to decide whether to roll back.
/// The server runs native code and browser clients run WASM, so trig functions can differ in the
/// last bit. A small tolerance stops those harmless differences from causing a rollback every tick.
const MISPREDICT_EPSILON: f32 = 1e-3;

impl PartialEq for Position {
    fn eq(&self, other: &Self) -> bool {
        self.0.abs_diff_eq(other.0, MISPREDICT_EPSILON)
    }
}

impl PartialEq for Velocity {
    fn eq(&self, other: &Self) -> bool {
        self.0.abs_diff_eq(other.0, MISPREDICT_EPSILON)
    }
}

impl Ease for Position {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| Position(start.0.lerp(end.0, t)))
    }
}

impl Ease for Look {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| Look {
            yaw: lerp_angle(start.yaw, end.yaw, t),
            pitch: start.pitch + (end.pitch - start.pitch) * t,
        })
    }
}

/// Interpolate between angles the short way round, so a turn from 179° to -179° goes through 180°
/// and doesn't spin all the way back.
fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let delta = (b - a + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU) - core::f32::consts::PI;
    a + delta * t
}

/// Ammo, fire-rate cooldown and reload progress. Predicted, so the shooter's own ammo counter and
/// fire rate respond instantly.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Weapon {
    pub kind: crate::weapon::WeaponKind,
    /// Ticks until the next shot is allowed.
    pub cooldown: u16,
    /// Rounds in the magazine.
    pub ammo: u16,
    /// Spare rounds (reloading takes from these).
    pub reserve: u16,
    /// Ticks of reload remaining; 0 when not reloading.
    pub reload: u16,
}

/// A second weapon (assault's grenade launcher, the engineer's rocket launcher, recon's SMG), and
/// which is out. [`Weapon`] is always the one in
/// your hands; switching swaps it with `holstered`. Predicted, like `Weapon`.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Loadout {
    pub holstered: Option<Weapon>,
    /// The secondary weapon is the one out.
    pub secondary_active: bool,
}

impl Loadout {
    pub fn for_class(class: crate::classes::Class) -> Self {
        Self { holstered: class.secondary().map(Weapon::new), secondary_active: false }
    }

    /// Add `n` magazines to each weapon (the one out and the holstered one). Returns whether
    /// anything was added.
    pub fn give_magazines(&mut self, weapon: &mut Weapon, n: u16) -> bool {
        let a = weapon.give_magazines(n);
        let b = self.holstered.as_mut().is_some_and(|h| h.give_magazines(n));
        a || b
    }

    /// Both weapons are carrying all the spare rounds they can.
    pub fn all_full(&self, weapon: &Weapon) -> bool {
        weapon.is_full() && self.holstered.is_none_or(|h| h.is_full())
    }

    /// The secondary weapon, wherever it is.
    pub fn secondary<'a>(&'a self, weapon: &'a Weapon) -> Option<&'a Weapon> {
        if self.secondary_active { Some(weapon) } else { self.holstered.as_ref() }
    }
}

/// A guided rocket in flight (server-simulated, replicated with its `Position` so everyone sees
/// it steer). The shooter's peer, so their client can tell it's theirs.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RocketMarker(pub PeerId);

/// Server-authoritative only, never predicted: clients just display it.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Reflect)]
pub struct Health {
    pub hp: u16,
    /// Ticks until respawn. Non-zero means the player is dead.
    pub respawn_in: u16,
}

impl Health {
    pub fn full() -> Self {
        Self { hp: crate::weapon::MAX_HEALTH, respawn_in: 0 }
    }

    pub fn is_alive(&self) -> bool {
        self.respawn_in == 0
    }
}

/// Ticks of breath left while swimming: in deep water it runs down, and at zero you drown. It
/// refills (faster) once you're out.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Reflect)]
pub struct Breath(pub u16);

/// Six seconds in deep water.
pub const BREATH_TICKS: u16 = 6 * crate::FIXED_TIMESTEP_HZ as u16;

impl Default for Breath {
    fn default() -> Self {
        Breath(BREATH_TICKS)
    }
}

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Score {
    pub kills: u16,
    pub deaths: u16,
    /// Points for everything that helps the team: see [`ScoreReason`].
    pub points: u16,
    pub assists: u16,
    /// How many of the points came from taking and holding control points...
    pub objective: u16,
    /// ...and from looking after teammates and vehicles.
    pub support: u16,
}

impl Score {
    pub fn award(&mut self, reason: ScoreReason) {
        let n = reason.points();
        self.points = self.points.saturating_add(n);
        match reason {
            ScoreReason::Assist => self.assists += 1,
            ScoreReason::Capture | ScoreReason::Neutralise | ScoreReason::Defence => self.objective = self.objective.saturating_add(n),
            ScoreReason::Heal | ScoreReason::Resupply | ScoreReason::Repair => self.support = self.support.saturating_add(n),
            ScoreReason::Kill | ScoreReason::VehicleDestroyed => {}
        }
    }
}

/// Something that earns points.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub enum ScoreReason {
    Kill,
    /// Did a good part of the damage to someone a teammate then killed.
    Assist,
    /// A kill made on, or of someone on, a point your team holds.
    Defence,
    /// Destroyed a vehicle with the enemy in it.
    VehicleDestroyed,
    /// Was on a point when your team took it...
    Capture,
    /// ...or when the enemy lost it.
    Neutralise,
    /// Healed teammates (per 25 health), handed one a magazine, repaired a vehicle (per 100 hull).
    Heal,
    Resupply,
    Repair,
}

impl ScoreReason {
    pub fn points(self) -> u16 {
        match self {
            ScoreReason::Kill => 100,
            ScoreReason::Assist => 50,
            ScoreReason::Defence => 50,
            ScoreReason::VehicleDestroyed => 150,
            ScoreReason::Capture => 200,
            ScoreReason::Neutralise => 100,
            ScoreReason::Heal => 25,
            ScoreReason::Resupply => 20,
            ScoreReason::Repair => 25,
        }
    }

    /// For the HUD.
    pub fn label(self) -> &'static str {
        match self {
            ScoreReason::Kill => "KILL",
            ScoreReason::Assist => "ASSIST",
            ScoreReason::Defence => "DEFENCE",
            ScoreReason::VehicleDestroyed => "VEHICLE DESTROYED",
            ScoreReason::Capture => "POINT CAPTURED",
            ScoreReason::Neutralise => "POINT NEUTRALISED",
            ScoreReason::Heal => "HEALING",
            ScoreReason::Resupply => "RESUPPLY",
            ScoreReason::Repair => "REPAIR",
        }
    }
}

/// Sent to a player who has just earned points (they're already in their [`Score`]): what for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScoreAwarded {
    pub reason: ScoreReason,
}

// ---------------------------------------------------------------------------------------------
// Messages (server -> client events)
// ---------------------------------------------------------------------------------------------

/// Someone else fired: draw their projectile. Purely cosmetic on the client.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShotFired {
    pub shooter: PeerId,
    pub kind: crate::weapon::ShotKind,
    pub origin: Vec3,
    pub velocity: Vec3,
}

/// Sent to the shooter when one of their projectiles hits someone (for the hit marker).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HitConfirmed {
    pub damage: u16,
    pub headshot: bool,
    pub kill: bool,
}

/// Sent to the victim, so they can see which direction they're being shot from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Damaged {
    pub from: Vec3,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillCause {
    Plasma,
    Headshot,
    Roadkill,
    /// Killed when the vehicle you were in blew up.
    Explosion,
    Grenade,
    Charge,
    /// Tank shell.
    Shell,
    /// Gunship nose gun.
    Autocannon,
    /// Hit the ground too hard (aircraft).
    Crash,
    /// Stayed out of their depth too long.
    Drowned,
    /// The engineer's guided rocket.
    Rocket,
    /// The Wasp's gun.
    Pulse,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KillFeed {
    pub killer: PeerId,
    pub victim: PeerId,
    pub cause: KillCause,
    /// Where the killing shot (or blast) came from: the body falls away from it.
    pub from: Vec3,
    /// What fired it, if anything did.
    pub shot: Option<crate::weapon::ShotKind>,
    /// Where the killer's feet were, and the health they had left (0: they're dead too).
    pub killer_at: Vec3,
    pub killer_hp: u16,
}

/// A vehicle was destroyed here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Exploded {
    pub at: Vec3,
    /// Blast radius, for the size of the effect.
    pub radius: f32,
}

/// Client -> server: call me this. Sent once connected; the server sanitises it and makes it unique.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SetName(pub String);

/// What a ping marks.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PingKind {
    /// "Look here."
    Here,
    /// Take this control point (index into `conquest::points()`).
    Attack(u8),
    /// Hold this one.
    Defend(u8),
    /// An enemy soldier (spotted: the marker follows them).
    Enemy,
    /// An enemy vehicle of this kind (followed too).
    Vehicle(crate::vehicle::Vehicle),
}

impl PingKind {
    /// How long the marker stays up.
    pub fn secs(self) -> f32 {
        match self {
            PingKind::Enemy | PingKind::Vehicle(_) => 7.0,
            PingKind::Here => 10.0,
            PingKind::Attack(_) | PingKind::Defend(_) => 14.0,
        }
    }

    /// What the marker says.
    pub fn label(self) -> String {
        let point = |i: u8| crate::conquest::points().get(i as usize).map_or('?', |p| p.name);
        match self {
            PingKind::Here => "HERE".into(),
            PingKind::Attack(i) => format!("ATTACK {}", point(i)),
            PingKind::Defend(i) => format!("DEFEND {}", point(i)),
            PingKind::Enemy => "ENEMY".into(),
            PingKind::Vehicle(v) => format!("ENEMY {}", v.spec().name.to_uppercase()),
        }
    }

    /// Marks an enemy (rather than a place).
    pub fn is_spot(self) -> bool {
        matches!(self, PingKind::Enemy | PingKind::Vehicle(_))
    }
}

/// Client -> server: I'm pinging this. `target` is the enemy soldier spotted (or the driver of the
/// vehicle), if any.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PingRequest {
    pub kind: PingKind,
    pub at: Vec3,
    pub target: Option<PeerId>,
}

/// Server -> a team: someone on it pinged.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PingPlaced {
    pub from: PeerId,
    pub kind: PingKind,
    pub at: Vec3,
    pub target: Option<PeerId>,
}

/// Seconds between one player's pings.
pub const PING_COOLDOWN_SECS: f32 = 0.6;

/// Client -> server: put me on this team.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ChooseTeam(pub crate::conquest::Team);

/// Losing one is fine: used for cosmetic shot effects.
pub struct UnreliableChannel;
/// Must arrive: hit confirmations, the kill feed.
pub struct ReliableChannel;

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

/// One tick of player input. The client sends this to the server, and both sides use it to
/// advance the simulation.
#[derive(Serialize, Deserialize, Debug, Default, PartialEq, Clone, Reflect)]
pub struct PlayerInput {
    /// -1, 0 or 1.
    pub forward: i8,
    /// -1 (left), 0 or 1 (right).
    pub strafe: i8,
    pub jump: bool,
    pub sprint: bool,
    pub fire: bool,
    pub reload: bool,
    /// Get in or out of a vehicle (E).
    pub interact: bool,
    /// Where to respawn when dead: 0 = automatic, 1..=5 = control point A..E (if your team holds it).
    pub spawn_at: u8,
    /// Use your class gadget (G).
    pub gadget: bool,
    /// Set off your charges (F, engineer).
    pub detonate: bool,
    /// Class to respawn as: 0 = keep, 1..=4 = see `Class::from_choice`.
    pub class_choice: u8,
    /// Which weapon to have out: 0 = no preference, 1 = primary, 2 = secondary.
    pub slot: u8,
    /// Drop flares (X, flying an aircraft): see `crate::lockon`.
    pub flares: bool,
    /// Move to the vehicle's other seat, if it's free (C).
    pub switch_seat: bool,
    /// The look direction is absolute (not a delta), so a dropped input packet can't make the
    /// server's aim drift away from the client's.
    pub look: Look,
}

impl MapEntities for PlayerInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

// ---------------------------------------------------------------------------------------------
// Protocol registration
// ---------------------------------------------------------------------------------------------

pub struct ProtocolPlugin;

impl Plugin for ProtocolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(input::native::InputPlugin::<PlayerInput> {
            config: input::InputConfig {
                // Each input message carries the client's interpolation delay: how far in the past
                // it's seeing other players. The server uses it for lag compensation.
                lag_compensation: true,
                ..default()
            },
        });

        app.add_channel::<UnreliableChannel>(ChannelSettings {
            mode: ChannelMode::UnorderedUnreliable,
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.add_channel::<ReliableChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::Bidirectional);
        app.register_message::<ShotFired>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<HitConfirmed>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<Damaged>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<ScoreAwarded>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<KillFeed>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<Exploded>().add_direction(NetworkDirection::ServerToClient);
        app.register_message::<ChooseTeam>().add_direction(NetworkDirection::ClientToServer);
        app.register_message::<SetName>().add_direction(NetworkDirection::ClientToServer);
        app.register_message::<PingRequest>().add_direction(NetworkDirection::ClientToServer);
        app.register_message::<PingPlaced>().add_direction(NetworkDirection::ServerToClient);

        app.component::<PlayerId>().replicate();
        app.component::<PlayerColor>().replicate();
        app.component::<PlayerName>().replicate();

        app.component::<Position>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Velocity>().replicate().predict();
        app.component::<Look>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Weapon>().replicate().predict();
        app.component::<Loadout>().replicate().predict();
        app.component::<RocketMarker>().replicate();
        app.component::<crate::classes::Class>().replicate();
        app.component::<crate::classes::Gadget>().replicate().predict();
        app.component::<crate::classes::GrenadeMarker>().replicate();
        app.component::<crate::classes::ChargeMarker>().replicate();
        app.component::<Health>().replicate();
        app.component::<Score>().replicate();
        app.component::<Breath>().replicate();

        app.component::<crate::vehicle::Vehicle>().replicate();
        app.component::<crate::vehicle::VehicleHealth>().replicate();
        app.component::<crate::vehicle::VehicleWeapon>().replicate().predict();
        app.component::<crate::vehicle::BikeState>().replicate().predict();
        app.component::<crate::vehicle::Seated>().replicate();
        app.component::<crate::lockon::LockOn>().replicate();
        app.component::<crate::lockon::Flares>().replicate();
        app.component::<crate::vehicle::MissileRack>().replicate();
        app.component::<crate::vehicle::MountedGun>().replicate();
        app.component::<crate::lockon::MissileMarker>().replicate();

        app.component::<crate::conquest::Team>().replicate();
        app.component::<crate::conquest::ControlPoint>().replicate();
        app.component::<crate::conquest::PointState>().replicate();
        app.component::<crate::conquest::MatchState>().replicate();
        app.component::<crate::map::MapName>().replicate();
        app.component::<crate::level::Rubble>().replicate();
        app.component::<crate::supply::SupplyState>().replicate();
        app.component::<crate::supply::AmmoPouch>().replicate();
        // Avian's Position/Rotation/velocities are registered by LightyearAvianPlugin.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned_up() {
        assert_eq!(sanitize_name("  Ace  "), Some("Ace".into()));
        assert_eq!(sanitize_name("a   b\tc"), Some("a b c".into()));
        assert_eq!(sanitize_name("Zoë\u{1F600}!"), Some("Zo!".into()));
        assert_eq!(sanitize_name("abcdefghijklmnopqrstuvwxyz"), Some("abcdefghijklmnop".into()));
        assert_eq!(sanitize_name("   \n "), None);
        assert_eq!(sanitize_name(""), None);
    }
}

//! Firing: the one way a shot gets into the world, whoever or whatever fired it.

use crate::combat::Projectile;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::conquest::Team;
use shared::lockon::MissileMarker;
use shared::protocol::*;
use shared::weapon::ShotKind;

/// A shot to fire. See [`Shots::fire`].
pub struct Shot<'a> {
    pub shooter: Entity,
    pub peer: PeerId,
    /// The shooter's connection (none for bots).
    pub controlled_by: Option<&'a ControlledBy>,
    pub team: Team,
    /// The vehicle the shooter is in, which the shot won't hit.
    pub vehicle: Option<Entity>,
    pub kind: ShotKind,
    pub origin: Vec3,
    pub velocity: Vec3,
    /// The aircraft it homes in on.
    pub homing: Option<Entity>,
    /// Whether the shooter's client predicts these, so has drawn its own already. If not, it's
    /// told about it like everyone else.
    pub predicted: bool,
}

/// What it takes to fire: spawns the server's projectile and tells the clients.
#[derive(SystemParam)]
pub struct Shots<'w, 's> {
    pub commands: Commands<'w, 's>,
    links: Query<'w, 's, &'static InterpolationDelay, With<ClientOf>>,
    sender: ServerMultiMessageSender<'w, 's>,
    server: Single<'w, 's, &'static Endpoint, With<Server>>,
}

impl Shots<'_, '_> {
    pub fn fire(&mut self, shot: Shot) {
        let Shot { shooter, peer, controlled_by, team, vehicle, kind, origin, velocity, homing, predicted } = shot;
        // Steered by its shooter while they hold the trigger (`combat::guide_rockets`).
        let guided = matches!(kind, ShotKind::Rocket | ShotKind::WingMissile);
        let mut projectile = self.commands.spawn(Projectile {
            shooter,
            shooter_vehicle: vehicle,
            team,
            kind,
            pos: origin,
            vel: velocity,
            ticks_left: kind.spec().lifetime_ticks,
            // Bots have no connection, and see the world as it is now.
            delay: controlled_by.and_then(|c| self.links.get(c.owner).ok()).copied().unwrap_or_default(),
            guided,
            homing,
        });
        if guided || kind == ShotKind::Missile {
            // These turn in flight, so clients can't extrapolate them like other shots: they're
            // replicated, and drawn where the server says.
            projectile.insert((
                Name::new("Rocket"),
                RocketMarker(peer),
                Position(origin),
                Replicate::to_clients(NetworkTarget::All),
                InterpolationTarget::to_clients(NetworkTarget::All),
            ));
        }
        if let Some(target) = homing {
            projectile.insert(MissileMarker { target });
        }
        let to = if predicted { NetworkTarget::AllExceptSingle(peer) } else { NetworkTarget::All };
        let msg = ShotFired { shooter: peer, kind, origin, velocity };
        if let Err(e) = self.sender.send::<_, UnreliableChannel>(&msg, &self.server, &to) {
            warn!("Failed to send ShotFired: {e:?}");
        }
    }
}

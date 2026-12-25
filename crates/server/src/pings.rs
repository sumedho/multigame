//! Pings: a player marks something for their team (an enemy, a vehicle, a control point to attack
//! or defend, or just a place). The client works out what's under the crosshair and asks; the
//! server rate-limits it and passes it on to that player's teammates only. Bots spot the enemies
//! they start fighting the same way, so a player on a team of bots still gets told.

use crate::events::{EventLog, GameEvent, peer_name};
use bevy::prelude::*;
use bevy::platform::collections::HashMap;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::conquest::{POINT_COUNT, Team};
use shared::protocol::*;

pub struct PingsPlugin;

impl Plugin for PingsPlugin {
    fn build(&self, app: &mut App) {
        // Messages are read in Update (see CLAUDE.md); bots queue theirs from FixedUpdate.
        app.init_resource::<PingQueue>().add_systems(Update, (receive_pings, send_pings).chain());
    }
}

/// No ping is further out than this from the middle of the map, on any axis (the map is ~400 m
/// across; this leaves plenty of room for aircraft).
const PING_MAX_COORD: f32 = 2000.0;

/// Pings waiting to go out (from players' requests and from bots).
#[derive(Resource, Default)]
pub struct PingQueue(pub Vec<QueuedPing>);

pub struct QueuedPing {
    /// The player pinging.
    pub from: Entity,
    pub kind: PingKind,
    pub at: Vec3,
    pub target: Option<PeerId>,
}

fn receive_pings(
    mut links: Query<(Entity, &mut MessageReceiver<PingRequest>), With<ClientOf>>,
    players: Query<(Entity, &ControlledBy)>,
    mut queue: ResMut<PingQueue>,
) {
    for (link, mut receiver) in &mut links {
        for ping in receiver.receive() {
            if let Some((from, _)) = players.iter().find(|(_, c)| c.owner == link) {
                queue.0.push(QueuedPing { from, kind: ping.kind, at: ping.at, target: ping.target });
            }
        }
    }
}

fn send_pings(
    mut queue: ResMut<PingQueue>,
    players: Query<(Entity, &PlayerId, &Team, &Health)>,
    time: Res<Time>,
    mut last: Local<HashMap<Entity, f32>>,
    mut sender: ServerMultiMessageSender,
    server: Option<Single<&Endpoint, With<Server>>>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut orders: ResMut<crate::bots::Orders>,
) {
    let now = time.elapsed_secs();
    for ping in queue.0.drain(..) {
        let Ok((_, id, team, health)) = players.get(ping.from) else {
            continue;
        };
        // (A modified client could send anything: keep it to a real place on the map.)
        let on_map = ping.at.is_finite() && ping.at.abs().max_element() < PING_MAX_COORD;
        let valid = on_map
            && match ping.kind {
                PingKind::Attack(i) | PingKind::Defend(i) => (i as usize) < POINT_COUNT,
                _ => true,
            };
        if !health.is_alive() || !valid || last.get(&ping.from).is_some_and(|t| now - t < PING_COOLDOWN_SECS) {
            continue;
        }
        last.insert(ping.from, now);
        log.push(timeline.tick(), GameEvent::Pinged { peer: peer_name(id.0), what: ping.kind.label() });
        // A real player's "attack" or "defend": an order for the bots on their team nearby.
        if !matches!(id.0, PeerId::Local(_))
            && let PingKind::Attack(i) | PingKind::Defend(i) = ping.kind
        {
            orders.0.push(crate::bots::Order {
                team: *team,
                point: i as usize,
                defend: matches!(ping.kind, PingKind::Defend(_)),
                at: ping.at,
                ttl: crate::bots::ORDER_TICKS,
            });
        }
        // Only to this team's real players (bots don't need telling).
        let to: Vec<PeerId> = players
            .iter()
            .filter(|(_, p, t, _)| *t == team && matches!(p.0, PeerId::Netcode(_)))
            .map(|(_, p, ..)| p.0)
            .collect();
        let Some(server) = server.as_deref() else {
            continue;
        };
        if to.is_empty() {
            continue;
        }
        let msg = PingPlaced { from: id.0, kind: ping.kind, at: ping.at, target: ping.target };
        if let Err(e) = sender.send::<_, ReliableChannel>(&msg, server, &NetworkTarget::Only(to.into_iter().collect())) {
            warn!("Failed to send a ping: {e:?}");
        }
    }
}

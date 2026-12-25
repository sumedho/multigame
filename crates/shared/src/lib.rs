//! Code shared by the client and the server.
//!
//! Anything that affects the simulation (movement, collision, the level layout) lives here so the
//! client's prediction runs exactly the same logic as the authoritative server. That's the main
//! reason for building the whole project in Rust.
// Bevy systems routinely have "complex" query types and many parameters.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod analysis;
pub mod classes;
pub mod conquest;
pub mod level;
pub mod lockon;
pub mod map;
pub mod movement;
pub mod nav;
pub mod protocol;
pub mod supply;
pub mod terrain;
pub mod tuning;
pub mod vehicle;
pub mod weapon;

use bevy::prelude::*;
use core::time::Duration;

/// Simulation tick rate. Both client and server step `FixedUpdate` at this rate.
pub const FIXED_TIMESTEP_HZ: f64 = 64.0;
pub const TICK_DURATION: Duration = Duration::from_nanos((1e9 / FIXED_TIMESTEP_HZ) as u64);
/// How often the server sends state snapshots to clients (30 Hz). Other players are drawn a
/// little more than one of these in the past (lightyear's interpolation delay is 1.2 send
/// intervals, plus the latency), so this sets how stale they look. It was 20 Hz.
pub const SEND_INTERVAL: Duration = Duration::from_millis(33);

pub const SERVER_PORT: u16 = 5888;

/// Netcode.io protocol id: a hash of this crate's source, the maps and `Cargo.lock`, worked out by
/// `build.rs`. Prediction needs the same code on both sides, not just the same messages, so a
/// client and a server built from different source don't connect.
pub const PROTOCOL_ID: u64 = include!(concat!(env!("OUT_DIR"), "/protocol_id.rs"));
/// Netcode.io private key. Dev only: a real deployment issues connect tokens from a backend
/// and keeps this secret on the server.
pub const DEV_PRIVATE_KEY: [u8; 32] = [0; 32];

pub struct SharedPlugin;

impl Plugin for SharedPlugin {
    fn build(&self, app: &mut App) {
        use avian3d::prelude::*;
        app.add_plugins(protocol::ProtocolPlugin);

        // Physics (vehicles). Lightyear replicates, predicts and rolls back Avian's Position,
        // Rotation and velocities, and writes them to Transform for rendering.
        app.add_plugins(lightyear::avian3d::plugin::LightyearAvianPlugin {
            replication_mode: lightyear::avian3d::plugin::AvianReplicationMode::Position {
                sync_to_transform: false,
            },
            rollback_resources: false,
            ..default()
        });
        app.add_plugins(
            PhysicsPlugins::default()
                .build()
                // Lightyear handles Position <-> Transform.
                .disable::<PhysicsTransformPlugin>()
                .disable::<PhysicsInterpolationPlugin>()
                // Sleeping bodies don't play well with rollback.
                .disable::<IslandPlugin>()
                .disable::<IslandSleepingPlugin>(),
        );
        app.add_systems(Startup, vehicle::spawn_level_colliders);
        app.add_systems(FixedUpdate, vehicle::drive_vehicles);
        // (Not chained into FixedUpdate: an extra command flush there changes when freshly
        // spawned players' components appear.)
        app.add_systems(Update, vehicle::sync_level_colliders);
    }
}

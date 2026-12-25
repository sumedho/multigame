//! The authoritative game server, as a library.
//!
//! The binary (`main.rs`) adds networking, command-line flags and the dev API on top of
//! [`GamePlugin`]. Tests use [`sim::Sim`] to run the same game logic in-process, with no network,
//! stepping ticks as fast as possible.
// Bevy systems routinely have "complex" query types and many parameters.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod admin;
pub mod bots;
pub mod cert;
pub mod combat;
pub mod conquest;
#[cfg(debug_assertions)]
pub mod devapi;
pub mod events;
pub mod gadgets;
pub mod names;
pub mod pings;
pub mod score;
pub mod shots;
pub mod sim;
pub mod supplies;
pub mod vehicles;
pub mod web;

use bevy::prelude::*;
use lightyear::prelude::*;
use shared::protocol::*;

/// All server-side gameplay: combat, vehicles, conquest, bots, the event log.
#[derive(Default)]
pub struct GamePlugin {
    pub bots: bots::BotSettings,
    pub conquest: conquest::ConquestSettings,
}

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.bots.clone());
        app.insert_resource(self.conquest.clone());
        app.add_plugins((
            events::EventsPlugin,
            combat::CombatPlugin,
            conquest::ConquestPlugin,
            gadgets::GadgetsPlugin,
            bots::BotsPlugin,
            vehicles::VehiclesPlugin,
            names::NamesPlugin,
            supplies::SuppliesPlugin,
            pings::PingsPlugin,
            score::ScorePlugin,
        ));
    }
}

/// Everything a player entity needs, minus networking (who controls it, who it's replicated to).
pub fn player_bundle(peer: PeerId, spawn: Vec3, team: shared::conquest::Team) -> impl Bundle {
    (
        Name::new(format!("Player {peer:?}")),
        PlayerId(peer),
        team,
        PlayerColor(team.player_color(peer.to_bits())),
        PlayerName(names::default_name(peer)),
        Position(spawn),
        Velocity::default(),
        Look { yaw: shared::level::yaw_towards_center(spawn), pitch: 0.0 },
        combat::new_player_bundle(),
        vehicles::InteractLatch::default(),
        vehicles::SeatSwitch::default(),
        gadgets::GadgetLatch::default(),
    )
}

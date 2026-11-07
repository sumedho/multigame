//! Player names: clients ask for one with `SetName`; bots get callsigns.

use crate::events::{EventLog, GameEvent, peer_name};
use bevy::prelude::*;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::protocol::{PlayerId, PlayerName, SetName, sanitize_name};

pub struct NamesPlugin;

impl Plugin for NamesPlugin {
    fn build(&self, app: &mut App) {
        // Messages are read in Update: lightyear drops unread ones every frame.
        app.add_systems(Update, set_names);
    }
}

/// The name a player has until they pick one.
pub fn default_name(peer: PeerId) -> String {
    format!("Player-{:04X}", peer.to_bits() & 0xFFFF)
}

const CALLSIGNS: [&str; 24] = [
    "Kestrel", "Viper", "Rook", "Mako", "Talon", "Bishop", "Nomad", "Vega", "Orca", "Jinx", "Halcyon", "Brick",
    "Dagger", "Lynx", "Quill", "Sable", "Torque", "Wren", "Zephyr", "Gristle", "Pike", "Moth", "Flint", "Echo",
];

/// A bot's name, e.g. "Kestrel (bot)".
pub fn bot_name(index: u32) -> String {
    let base = CALLSIGNS[index as usize % CALLSIGNS.len()];
    match index as usize / CALLSIGNS.len() {
        0 => format!("{base} (bot)"),
        n => format!("{base}{} (bot)", n + 1),
    }
}

/// `wanted`, or `wanted 2`, `wanted 3`... whichever nobody else is using.
pub fn unique_name(wanted: &str, taken: &[&str]) -> String {
    if !taken.contains(&wanted) {
        return wanted.to_string();
    }
    (2..)
        .map(|n| {
            // Keep the suffix within the length limit.
            let suffix = format!(" {n}");
            let keep = shared::protocol::MAX_NAME_LEN.saturating_sub(suffix.len()).min(wanted.len());
            format!("{}{suffix}", wanted[..keep].trim_end())
        })
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap()
}

fn set_names(
    mut links: Query<(Entity, &mut MessageReceiver<SetName>), With<ClientOf>>,
    mut players: Query<(Entity, &ControlledBy, &PlayerId, &mut PlayerName)>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    for (link, mut receiver) in &mut links {
        for SetName(raw) in receiver.receive() {
            let Some(wanted) = sanitize_name(&raw) else {
                continue;
            };
            let Some(me) = players.iter().find(|(_, c, ..)| c.owner == link).map(|(e, ..)| e) else {
                continue;
            };
            let taken: Vec<String> =
                players.iter().filter(|(e, ..)| *e != me).map(|(.., n)| n.0.clone()).collect();
            let name = unique_name(&wanted, &taken.iter().map(String::as_str).collect::<Vec<_>>());
            let (_, _, id, mut current) = players.get_mut(me).unwrap();
            if current.0 != name {
                info!("{} is now called {name}", peer_name(id.0));
                log.push(timeline.tick(), GameEvent::NameSet { peer: peer_name(id.0), name: name.clone() });
                current.0 = name;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_unique() {
        assert_eq!(unique_name("Ace", &[]), "Ace");
        assert_eq!(unique_name("Ace", &["Ace"]), "Ace 2");
        assert_eq!(unique_name("Ace", &["Ace", "Ace 2"]), "Ace 3");
        assert_eq!(unique_name("abcdefghijklmnop", &["abcdefghijklmnop"]), "abcdefghijklmn 2");
    }

    #[test]
    fn bots_get_callsigns() {
        assert_eq!(bot_name(0), "Kestrel (bot)");
        assert_eq!(bot_name(24), "Kestrel2 (bot)");
    }
}

//! Following the server's map. The client loads its map at startup (`--map`, `#map=` in the
//! browser, Highlands otherwise), before it can know what the server is running; the server
//! replicates `MapName` on the match entity, and if that's a different map the client disconnects
//! (so the server doesn't keep a ghost of it on a team) and starts again on that map: natively a
//! new copy of itself with the same command line plus `--map`, in the browser by reloading the
//! page with `#map=`. Scripts pass `--map` themselves, so their clients never need to.
//!
//! The same happens mid-game when the server switches map (its admin page): it changes
//! `MapName` first, then restarts on the new map, and the restarted client keeps trying to
//! connect until it's back (`net.rs`).

use bevy::prelude::*;
use lightyear::prelude::client::*;
use shared::map::MapName;

pub struct MapSyncPlugin;

impl Plugin for MapSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, follow_server_map);
    }
}

/// The server's map, once we know it's not ours, and frames since disconnecting.
#[derive(Default)]
struct Pending(Option<(String, u32)>);

fn follow_server_map(
    names: Query<&MapName, Changed<MapName>>,
    clients: Query<Entity, With<Client>>,
    mut pending: Local<Pending>,
    mut commands: Commands,
) {
    if let Some((map, frames)) = &mut pending.0 {
        // A few frames for the disconnect to go out, then restart.
        *frames += 1;
        if *frames == 5 {
            restart_on(map);
        }
        return;
    }
    for name in &names {
        if name.0 == shared::map::selected() {
            continue;
        }
        if shared::map::map_json(&name.0).is_none() {
            error!("The server is running a map this client doesn't have: {}", name.0);
            continue;
        }
        warn!("The server is running {}, not {}: restarting on it", name.0, shared::map::selected());
        for client in &clients {
            commands.trigger(Disconnect { entity: client });
        }
        pending.0 = Some((name.0.clone(), 0));
    }
}

#[cfg(not(target_family = "wasm"))]
fn restart_on(map: &str) {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Drop any `--map x` / `--map=x` already there.
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--map" {
            args.drain(i..(i + 2).min(args.len()));
        } else if args[i].starts_with("--map=") {
            args.remove(i);
        } else {
            i += 1;
        }
    }
    args.extend(["--map".to_string(), map.to_string()]);
    let Ok(exe) = std::env::current_exe() else {
        error!("Can't find this program to restart it: start it again with --map {map}");
        return;
    };
    // A fresh process (replacing this one in place with exec left a windowed client unable to
    // finish connecting on macOS).
    match std::process::Command::new(exe).args(&args).spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => error!("Couldn't restart with --map {map}: {e}"),
    }
}

#[cfg(target_family = "wasm")]
fn restart_on(map: &str) {
    let Some(location) = web_sys::window().map(|w| w.location()) else { return };
    let hash = location.hash().unwrap_or_default();
    let mut params: Vec<String> =
        hash.trim_start_matches('#').split('&').filter(|kv| !kv.is_empty() && !kv.starts_with("map=")).map(String::from).collect();
    params.push(format!("map={map}"));
    let _ = location.set_hash(&params.join("&"));
    let _ = location.reload();
}

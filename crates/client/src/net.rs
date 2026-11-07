//! Connecting to the server.

use bevy::prelude::*;
use core::net::{Ipv4Addr, SocketAddr};
use lightyear::netcode::NetcodeClient;
use lightyear::netcode::client_plugin::NetcodeConfig;
use lightyear::prelude::client::*;
use lightyear::connection::client::Connected;
use lightyear::prelude::*;

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn build(&self, app: &mut App) {
        // Connect when leaving the menu (straight away when there's no menu).
        app.add_systems(OnEnter(crate::GameState::Playing), connect).add_systems(Update, send_name);
    }
}

/// A server address given explicitly: on the command line, or `server=` in the page URL.
#[cfg(not(target_family = "wasm"))]
pub fn explicit_server(args: &crate::Args) -> Option<SocketAddr> {
    args.server
}

#[cfg(target_family = "wasm")]
pub fn explicit_server(args: &crate::Args) -> Option<SocketAddr> {
    args.server.or_else(|| url_param("server").and_then(|s| s.parse().ok()))
}

/// Where to connect when nothing says otherwise: the host that served the page (browser), or
/// this machine.
pub fn fallback_server() -> SocketAddr {
    let local = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), shared::SERVER_PORT);
    #[cfg(target_family = "wasm")]
    {
        // Only works for an IP literal, since there's no DNS lookup here.
        let host = web_sys::window().and_then(|w| w.location().hostname().ok());
        let ip = match host.as_deref() {
            Some("localhost") | None => None,
            Some(h) => h.parse().ok(),
        };
        if let Some(ip) = ip {
            return SocketAddr::new(ip, shared::SERVER_PORT);
        }
    }
    local
}

/// Reads `key` from the page URL's `#key=value&...`.
#[cfg(target_family = "wasm")]
fn url_param(key: &str) -> Option<String> {
    let hash = web_sys::window()?.location().hash().ok()?;
    hash.trim_start_matches('#')
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.to_string())
}

/// Where to connect and how to authenticate the server's certificate.
struct ConnectTarget {
    server_addr: SocketAddr,
    /// Hex SHA-256 digest of the server certificate. Required in the browser for self-signed
    /// certificates; empty on native, where the dev build skips validation.
    certificate_digest: String,
}

fn connect_target(args: &crate::Args) -> ConnectTarget {
    let server_addr = explicit_server(args).unwrap_or_else(fallback_server);
    #[cfg(target_family = "wasm")]
    let certificate_digest = {
        let digest = url_param("digest").unwrap_or_default();
        if digest.is_empty() {
            error!("No #digest=... in the URL; the browser will reject the server's self-signed certificate");
        }
        digest
    };
    #[cfg(not(target_family = "wasm"))]
    let certificate_digest = String::new();
    ConnectTarget { server_addr, certificate_digest }
}

/// Tell the server our name once we're in.
fn send_name(
    args: Res<crate::Args>,
    joined: Query<(), Added<crate::player::LocalPlayer>>,
    mut senders: Query<&mut MessageSender<shared::protocol::SetName>, (With<Client>, With<Connected>)>,
) {
    let Some(name) = args.name.clone() else {
        return;
    };
    if joined.is_empty() {
        return;
    }
    for mut sender in &mut senders {
        sender.send::<shared::protocol::ReliableChannel>(shared::protocol::SetName(name.clone()));
    }
}

fn connect(args: Res<crate::Args>, mut commands: Commands) -> Result {
    let target = connect_target(&args);
    // Netcode.io needs a unique id per client. Real auth (connect tokens from a backend) comes later.
    let client_id = getrandom::u64().map_err(|e| format!("getrandom failed: {e}"))?;
    info!("Connecting to {} as client {client_id:x}", target.server_addr);

    commands.insert_resource(PredictionManager::default());
    let auth = Authentication::Manual {
        server_addr: target.server_addr,
        client_id,
        private_key: shared::DEV_PRIVATE_KEY,
        protocol_id: shared::PROTOCOL_ID,
    };
    let netcode = NetcodeClient::new(
        auth,
        NetcodeConfig { client_timeout_secs: 3, token_expire_secs: -1, ..default() },
    )?;
    let client = commands
        .spawn((
            Name::new("Client"),
            Client,
            ReplicationReceiver,
            Link::default(),
            LocalAddr(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0)),
            PeerAddr(target.server_addr),
            netcode,
            WebTransportClientIo {
                certificate_digest: target.certificate_digest,
                target: None,
            },
        ))
        .id();
    commands.trigger(Connect { entity: client });
    Ok(())
}

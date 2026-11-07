//! Connecting to the server.

use bevy::prelude::*;
use core::net::{Ipv4Addr, SocketAddr};
use lightyear::netcode::NetcodeClient;
use lightyear::netcode::client_plugin::NetcodeConfig;
use lightyear::prelude::client::*;
use lightyear::prelude::*;

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, connect);
    }
}

/// Where to connect and how to authenticate the server's certificate.
struct ConnectTarget {
    server_addr: SocketAddr,
    /// Hex SHA-256 digest of the server certificate. Required in the browser for self-signed
    /// certificates; empty on native, where the dev build skips validation.
    certificate_digest: String,
}

#[cfg(not(target_family = "wasm"))]
fn connect_target(args: &crate::Args) -> ConnectTarget {
    let server_addr = args.server.unwrap_or(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), shared::SERVER_PORT));
    ConnectTarget { server_addr, certificate_digest: String::new() }
}

/// Reads `#digest=HEX&server=host:port` from the page URL.
#[cfg(target_family = "wasm")]
fn connect_target(_args: &crate::Args) -> ConnectTarget {
    let location = web_sys::window().expect("no window").location();
    let hash = location.hash().unwrap_or_default();
    let param = |key: &str| {
        hash.trim_start_matches('#')
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    };
    let certificate_digest = param("digest").unwrap_or_default();
    if certificate_digest.is_empty() {
        error!("No #digest=... in the URL; the browser will reject the server's self-signed certificate");
    }
    let server_addr = param("server")
        .and_then(|s| s.parse().ok())
        .or_else(|| {
            // Default to the host that served the page. Only works for an IP literal, since
            // there's no DNS lookup here.
            let host = location.hostname().ok()?;
            let ip = if host == "localhost" { Ipv4Addr::LOCALHOST.into() } else { host.parse().ok()? };
            Some(SocketAddr::new(ip, shared::SERVER_PORT))
        })
        .unwrap_or(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), shared::SERVER_PORT));
    ConnectTarget { server_addr, certificate_digest }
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

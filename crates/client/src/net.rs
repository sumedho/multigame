//! Connecting to the server.

use bevy::prelude::*;
use core::net::{Ipv4Addr, SocketAddr};
use lightyear::netcode::NetcodeClient;
use lightyear::netcode::client_plugin::NetcodeConfig;
use lightyear::prelude::client::*;
use lightyear::connection::client::{Connected, Disconnected};
use lightyear::prelude::*;

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn build(&self, app: &mut App) {
        // Connect when leaving the menu (straight away when there's no menu).
        app.add_systems(OnEnter(crate::GameState::Playing), connect)
            .add_systems(Update, (send_name, retry_connect.run_if(in_state(crate::GameState::Playing))));
    }
}

/// A server to join: its address, and the name to reach it by when it was given one. In the
/// browser a named server is connected to by name (a real certificate only matches its name;
/// there's no DNS lookup here), and `addr` only carries its port.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerTarget {
    pub addr: SocketAddr,
    pub host: Option<String>,
}

impl std::fmt::Display for ServerTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match &self.host {
            Some(host) => write!(f, "{host}:{}", self.addr.port()),
            None => write!(f, "{}", self.addr),
        }
    }
}

/// "192.168.1.20:5888", "[::1]:5888" or "game.example.com:5888" (looked up here natively).
pub fn parse_server(text: &str) -> Result<ServerTarget, String> {
    let text = text.trim();
    if let Ok(addr) = text.parse::<SocketAddr>() {
        return Ok(ServerTarget { addr, host: None });
    }
    let bad = || format!("\"{text}\" isn't a server like 192.168.1.20:5888 or game.example.com:5888.");
    let (host, port) = text.rsplit_once(':').ok_or_else(bad)?;
    let port: u16 = port.parse().map_err(|_| bad())?;
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
        return Err(bad());
    }
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(ServerTarget { addr: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port), host: None });
    }
    #[cfg(not(target_family = "wasm"))]
    {
        use std::net::ToSocketAddrs;
        // (The server listens on IPv4.)
        let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|e| format!("Can't find {host}: {e}"))?.collect();
        let addr = addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()).copied().ok_or_else(|| format!("Can't find {host}"))?;
        Ok(ServerTarget { addr, host: None })
    }
    #[cfg(target_family = "wasm")]
    Ok(ServerTarget { addr: SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port), host: Some(host.to_string()) })
}

/// A server given explicitly: on the command line, by the menu, or `server=` in the page URL.
pub fn explicit_server(args: &crate::Args) -> Option<ServerTarget> {
    let given = args.server.map(|addr| ServerTarget { addr, host: args.server_host.clone() });
    #[cfg(target_family = "wasm")]
    let given = given.or_else(|| url_param("server").and_then(|s| parse_server(&s).ok()));
    given
}

/// Whether the game server itself served this page: it puts the game's `port=` in the URL.
pub fn page_from_server() -> bool {
    #[cfg(target_family = "wasm")]
    return url_param("port").is_some();
    #[cfg(not(target_family = "wasm"))]
    false
}

/// Where to connect when nothing says otherwise: in the browser, the host that served the page
/// (on the game port it gave, or the default); natively, this machine.
pub fn fallback_server() -> ServerTarget {
    let local = ServerTarget { addr: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), shared::SERVER_PORT), host: None };
    #[cfg(target_family = "wasm")]
    {
        let port = url_param("port").and_then(|p| p.parse().ok()).unwrap_or(shared::SERVER_PORT);
        let host = web_sys::window().and_then(|w| w.location().hostname().ok()).unwrap_or_default();
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
            return ServerTarget { addr: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port), ..local };
        }
        if let Ok(ip) = host.parse::<core::net::IpAddr>() {
            return ServerTarget { addr: SocketAddr::new(ip, port), host: None };
        }
        return ServerTarget { addr: SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port), host: Some(host.to_string()) };
    }
    #[allow(unreachable_code)]
    local
}

/// Reads `key` from the page URL's `#key=value&...`.
#[cfg(target_family = "wasm")]
pub fn url_param(key: &str) -> Option<String> {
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
    /// `https://name:port` for a server reached by name (browser).
    url: Option<String>,
    /// Hex SHA-256 digest of the server certificate. Required in the browser for self-signed
    /// certificates; empty for a real certificate, and on native, where the dev build skips
    /// validation.
    certificate_digest: String,
}

fn connect_target(args: &crate::Args) -> ConnectTarget {
    let server = explicit_server(args).unwrap_or_else(fallback_server);
    let url = server.host.as_ref().map(|host| format!("https://{host}:{}", server.addr.port()));
    #[cfg(target_family = "wasm")]
    let certificate_digest = {
        let digest = url_param("digest").unwrap_or_default();
        if digest.is_empty() && url.is_none() {
            warn!("No #digest=... in the URL: fine for a server with a real certificate, but the browser will reject a self-signed one");
        }
        digest
    };
    #[cfg(not(target_family = "wasm"))]
    let certificate_digest = String::new();
    ConnectTarget { server_addr: server.addr, url, certificate_digest }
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
    spawn_client(&args, &mut commands)
}

/// How long to keep trying to get in: the server may still be starting, or restarting on a new
/// map (its admin page), in which case this client has just restarted too (`mapsync.rs`).
const RETRY_FOR_SECS: f32 = 60.0;

#[derive(Default)]
struct Retry {
    joined: bool,
    first_failure: Option<f32>,
    last_attempt: f32,
}

/// Until we've been in once (been given a player: a server about to restart on another map
/// lets clients connect but gives them none), start again with a fresh client whenever the
/// connection fails.
fn retry_connect(
    args: Res<crate::Args>,
    failed: Query<(Entity, &Disconnected), With<Client>>,
    replicated: Query<Entity, With<Remote>>,
    joined: Query<(), With<crate::player::LocalPlayer>>,
    time: Res<Time<Real>>,
    mut retry: Local<Retry>,
    mut commands: Commands,
) -> Result {
    if !joined.is_empty() {
        retry.joined = true;
    }
    if retry.joined {
        return Ok(());
    }
    let now = time.elapsed_secs();
    for (client, why) in &failed {
        let first = *retry.first_failure.get_or_insert(now);
        if now - first > RETRY_FOR_SECS || now - retry.last_attempt < 1.0 {
            continue;
        }
        retry.last_attempt = now;
        info!("Couldn't connect ({}); trying again (a server with a protocol other than {:016x} won't answer)", why.reason, shared::PROTOCOL_ID);
        commands.entity(client).despawn();
        // Whatever a server that then went away had sent (it may have let us in but not given us
        // a player, while about to restart on another map).
        for e in &replicated {
            commands.entity(e).try_despawn();
        }
        spawn_client(&args, &mut commands)?;
    }
    Ok(())
}

fn spawn_client(args: &crate::Args, commands: &mut Commands) -> Result {
    let target = connect_target(args);
    // Netcode.io needs a unique id per client. Real auth (connect tokens from a backend) comes later.
    let client_id = getrandom::u64().map_err(|e| format!("getrandom failed: {e}"))?;
    info!("Connecting to {} as client {client_id:x}", target.url.as_deref().map_or_else(|| target.server_addr.to_string(), str::to_string));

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
                target: target.url,
            },
        ))
        .id();
    commands.trigger(Connect { entity: client });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_typed_as_an_address_or_a_name() {
        let t = parse_server(" 192.168.1.20:5888 ").unwrap();
        assert_eq!((t.addr, t.host), ("192.168.1.20:5888".parse().unwrap(), None));
        assert_eq!(parse_server("[::1]:6000").unwrap().addr, "[::1]:6000".parse().unwrap());
        assert_eq!(parse_server("localhost:5888").unwrap().addr, "127.0.0.1:5888".parse().unwrap());
        // A name is looked up (natively).
        assert_eq!(parse_server("LocalHost:5900").unwrap().addr.port(), 5900);
        for bad in ["", "5888", "192.168.1.20", "game example.com:5888", "host:port", "a/b:1"] {
            assert!(parse_server(bad).is_err(), "{bad:?}");
        }
        let named = ServerTarget { addr: "0.0.0.0:5888".parse().unwrap(), host: Some("game.example.com".into()) };
        assert_eq!(named.to_string(), "game.example.com:5888");
    }
}

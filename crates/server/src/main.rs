//! Headless authoritative game server.
//!
//! `cargo run -p server -- --help` for options. It listens for WebTransport (QUIC) on UDP 5888 with
//! a self-signed certificate kept in `target/dev-cert` (reused across restarts, so the browser URL
//! stays the same). Once listening it prints one machine-readable line:
//!
//! ```text
//! READY port=5888 dev_api=http://127.0.0.1:5899 admin=http://127.0.0.1:5890 digest=ABCD... map=highlands protocol=0123... url=http://localhost:8090/#digest=ABCD...&map=highlands
//! ```
//!
//! `--map <id>` picks the map (`shared::map::MAPS`: highlands, atoll, narrows). Clients learn it
//! from the server and restart on it if they started on another.
//!
//! The admin page (`admin=` above; `game_server::admin`) changes bots, tickets and the map while
//! it runs, and restarts the round.
//!
//! A release build made by `scripts/package.sh` has the browser client in it and serves the game
//! page on `--web-port` (`game_server::web`): `http://localhost:8090/` on this machine,
//! `https://<its address>:8090/` for everyone else. `--tls-cert`/`--tls-key` give it a real
//! certificate for play over the internet; without one it uses its own (self-signed).

use bevy::app::ScheduleRunnerPlugin;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use clap::Parser;
use core::net::{Ipv4Addr, SocketAddr};
use lightyear::connection::client::Connected;
use lightyear::connection::server::Started;
use lightyear::netcode::NetcodeServer;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use game_server::bots::BotSettings;
use game_server::events::{EventLog, GameEvent, peer_name};
use game_server::conquest::ConquestSettings;
use game_server::{GamePlugin, player_bundle};
use std::io::IsTerminal;
use std::path::PathBuf;

#[derive(Parser, Debug, Clone, Resource)]
#[command(about = "Multigame authoritative server")]
struct Args {
    /// UDP port for WebTransport.
    #[arg(long, env = "SERVER_PORT", default_value_t = shared::SERVER_PORT)]
    port: u16,
    /// Extra certificate names (IPs or hostnames, comma-separated), e.g. your LAN IP.
    #[arg(long, env = "SERVER_SANS", value_delimiter = ',')]
    sans: Vec<String>,
    /// Where the reusable dev certificate is kept.
    #[arg(long, default_value = "target/dev-cert")]
    cert_dir: PathBuf,
    /// Number of training bots.
    #[arg(long, env = "BOTS", default_value_t = 0)]
    bots: usize,
    /// Bots shoot back.
    #[arg(long, env = "BOTS_SHOOT")]
    bots_shoot: bool,
    /// How good bots are: 1 (recruit) to 5 (veteran).
    #[arg(long, env = "BOT_SKILL", default_value_t = 3)]
    bot_skill: u8,
    /// Tickets per team per round.
    #[arg(long, env = "TICKETS", default_value_t = shared::conquest::DEFAULT_TICKETS)]
    tickets: u16,
    /// Bot movement: "wander" (play conquest) or "strafe" (a shooting range).
    #[arg(long, env = "BOTS_MOVE", default_value = "wander")]
    bots_move: String,
    /// Append gameplay events as JSON lines to this file.
    #[arg(long, env = "EVENTS_LOG")]
    events: Option<PathBuf>,
    /// Dev API port on 127.0.0.1 (debug builds only). 0 disables it.
    #[arg(long, env = "DEV_API_PORT", default_value_t = 5899)]
    dev_api_port: u16,
    /// Exit cleanly after this many seconds (for scripted tests).
    #[arg(long)]
    exit_after: Option<f32>,
    /// TCP port for the browser game page: served from here when this build has the client in it
    /// (`scripts/package.sh`) or with --web-dir, otherwise where `trunk serve` has it (for the
    /// printed URL). 0 turns serving it off.
    #[arg(long, env = "WEB_PORT", default_value_t = 8090)]
    web_port: u16,
    /// Address the game page listens on (when serving it).
    #[arg(long, env = "WEB_BIND", default_value = "0.0.0.0")]
    web_bind: core::net::IpAddr,
    /// Serve the browser client from this directory (a `trunk build --release` output) instead of
    /// the copy built into the server.
    #[arg(long, env = "WEB_DIR")]
    web_dir: Option<PathBuf>,
    /// A real TLS certificate (PEM chain, e.g. Let's Encrypt's fullchain.pem) for the game and its
    /// page, for play over the internet. Without one the server makes its own (fine on a LAN:
    /// players accept the browser's warning once). Needs --tls-key.
    #[arg(long, env = "TLS_CERT", requires = "tls_key")]
    tls_cert: Option<PathBuf>,
    /// The certificate's private key (PEM, e.g. privkey.pem).
    #[arg(long, env = "TLS_KEY", requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    /// The name or address players reach this server by (e.g. game.example.com: the name on
    /// the --tls-cert certificate), for the printed links. Default: this machine's LAN address
    /// (none with --tls-cert).
    #[arg(long, env = "PUBLIC_HOST")]
    public_host: Option<String>,
    /// Which map to play (highlands, atoll or narrows).
    #[arg(long, env = "MAP", default_value = "highlands")]
    map: String,
    /// Port for the admin web page (bots, tickets, map, restarting the round). 0 disables it.
    #[arg(long, env = "ADMIN_PORT", default_value_t = 5890)]
    admin_port: u16,
    /// Address the admin page listens on. Anything but 127.0.0.1 needs --admin-token.
    #[arg(long, env = "ADMIN_BIND", default_value = "127.0.0.1")]
    admin_bind: core::net::IpAddr,
    /// Password for the admin page (sent as the X-Admin-Token header).
    #[arg(long, env = "ADMIN_TOKEN")]
    admin_token: Option<String>,
    /// Don't open the admin page in the browser at startup (it only opens when run from a
    /// terminal anyway).
    #[arg(long, env = "NO_OPEN")]
    no_open: bool,
}

fn main() {
    let args = Args::parse();
    // First, before anything builds the terrain or the level.
    if let Err(e) = shared::map::select(&args.map) {
        eprintln!("--map: {e}");
        std::process::exit(2);
    }
    // Plain logs when output isn't a terminal (piped to a file or another program).
    if !std::io::stderr().is_terminal() {
        // SAFETY: single-threaded at this point, before Bevy starts any threads.
        unsafe { std::env::set_var("NO_COLOR", "1") };
    }

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(shared::TICK_DURATION / 2)),
        LogPlugin::default(),
        StatesPlugin,
        TransformPlugin,
    ));
    app.add_plugins(ServerPlugins { tick_duration: shared::TICK_DURATION });
    app.add_plugins(shared::SharedPlugin);
    app.insert_resource(ReplicationMetadata::new(shared::SEND_INTERVAL));

    if let Some(path) = &args.events {
        match EventLog::with_file(path) {
            Ok(log) => {
                app.insert_resource(log);
            }
            Err(e) => error!("Couldn't open events log {}: {e}", path.display()),
        }
    }
    app.add_plugins(GamePlugin {
        bots: BotSettings {
            count: args.bots,
            shoot: args.bots_shoot,
            strafe_only: args.bots_move == "strafe",
            seed: 0,
            skill: args.bot_skill,
        },
        conquest: ConquestSettings { tickets: args.tickets },
    });

    #[cfg(debug_assertions)]
    if args.dev_api_port != 0 {
        app.add_plugins(game_server::devapi::DevApiPlugin { port: args.dev_api_port });
    }
    app.add_plugins(game_server::admin::AdminPlugin {
        bind: args.admin_bind,
        port: args.admin_port,
        token: args.admin_token.clone(),
    });
    if let Some(secs) = args.exit_after {
        app.add_systems(Update, move |time: Res<Time<Real>>, mut exit: MessageWriter<AppExit>| {
            if time.elapsed_secs() >= secs {
                exit.write(AppExit::Success);
            }
        });
    }

    // The certificate: a real one, or our own (reused across restarts).
    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string(), "::1".to_string()];
    sans.extend(args.sans.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    let lan = game_server::web::lan_ip();
    let (identity, digest) = match (&args.tls_cert, &args.tls_key) {
        (Some(cert), Some(key)) => match game_server::cert::load_identity(cert, key) {
            Ok(identity) => (identity, None),
            Err(e) => {
                eprintln!("--tls-cert/--tls-key: {e}");
                std::process::exit(2);
            }
        },
        _ => {
            // (Named for this machine's LAN address too: some browsers want the name to match.)
            for name in lan.map(|ip| ip.to_string()).into_iter().chain(args.public_host.clone()) {
                if !sans.contains(&name) {
                    sans.push(name);
                }
            }
            let (identity, digest) = game_server::cert::dev_identity(&args.cert_dir, &sans);
            info!("Certificate names {sans:?}, digest {digest}");
            (identity, Some(digest))
        }
    };
    let web = start_web(&args, &identity, digest.clone());
    // (With a real certificate players must use its name, which we leave to --public-host.)
    let public_host = args.public_host.clone().or_else(|| if args.tls_cert.is_some() { None } else { lan.map(|ip| ip.to_string()) });
    app.insert_resource(Certificate { identity: Some(identity), digest });
    app.insert_resource(Web { serving: web, public_host });

    app.insert_resource(args);
    app.add_systems(Startup, start_server);
    app.add_observer(on_new_link);
    app.add_observer(on_client_connected);
    app.add_observer(on_started);
    app.run();
}

/// The game's certificate (taken by the server entity at startup), and its digest if it's our
/// own (browsers need that to accept a self-signed one).
#[derive(Resource)]
struct Certificate {
    identity: Option<wtransport::Identity>,
    digest: Option<String>,
}

/// The browser game page: where it's served (if it is), and the name players reach us by.
#[derive(Resource)]
struct Web {
    serving: Option<SocketAddr>,
    public_host: Option<String>,
}

/// Serve the browser client, if there's one to serve (built in, or --web-dir).
fn start_web(args: &Args, identity: &wtransport::Identity, digest: Option<String>) -> Option<SocketAddr> {
    use game_server::web;
    if args.web_port == 0 {
        return None;
    }
    let files = match &args.web_dir {
        Some(dir) if dir.join("index.html").exists() => web::Files::Dir(dir.clone()),
        Some(dir) => {
            eprintln!("--web-dir: no index.html in {}", dir.display());
            std::process::exit(2);
        }
        None if web::has_embedded_client() => web::Files::Embedded,
        None => return None,
    };
    let files_arg = args.tls_cert.as_deref().zip(args.tls_key.as_deref());
    let tls = match game_server::cert::tls_parts(files_arg, identity).and_then(|(chain, key)| web::tls_config(chain, key)) {
        Ok(tls) => tls,
        Err(e) => {
            eprintln!("Can't serve the game page over HTTPS: {e}");
            std::process::exit(2);
        }
    };
    let config = web::WebConfig {
        bind: SocketAddr::new(args.web_bind, args.web_port),
        files,
        tls,
        join: web::Join { game_port: args.port, digest, map: shared::map::selected().to_string() },
    };
    match web::serve(config) {
        Ok(addr) => Some(addr),
        Err(e) => {
            eprintln!("Can't serve the game page on {}:{}: {e} (something else on that port? --web-port)", args.web_bind, args.web_port);
            std::process::exit(2);
        }
    }
}

fn start_server(args: Res<Args>, mut certificate: ResMut<Certificate>, mut commands: Commands) {
    let identity = certificate.identity.take().expect("the certificate is only taken once");
    let addr = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), args.port);
    let server = commands
        .spawn((
            Name::new("Server"),
            NetcodeServer::new(NetcodeConfig {
                protocol_id: shared::PROTOCOL_ID,
                private_key: shared::DEV_PRIVATE_KEY,
                // Don't insist the client's token names our bind address (0.0.0.0): players reach
                // us by a LAN address or a domain name, which it never matches.
                server_addr_check: false,
                ..default()
            }),
            LocalAddr(addr),
            WebTransportEndpoint { certificate: identity },
            Server,
        ))
        .id();
    commands.trigger(Start { entity: server });
}

/// Print the READY line once the server is actually listening.
fn on_started(
    _trigger: On<Add<Started>>,
    args: Res<Args>,
    certificate: Res<Certificate>,
    web: Res<Web>,
    listening: Option<Res<game_server::admin::Listening>>,
    mut commands: Commands,
) {
    let dev_api = if cfg!(debug_assertions) && args.dev_api_port != 0 {
        format!("http://127.0.0.1:{}", args.dev_api_port)
    } else {
        "off".to_string()
    };
    let map = shared::map::selected();
    let digest = certificate.digest.clone().unwrap_or_default();
    let native = format!("cargo run -p client -- 127.0.0.1:{} --map {map}", args.port);
    let admin = game_server::admin::url(args.admin_bind, args.admin_port);
    let admin_up = args.admin_port != 0 && listening.is_some();
    info!("Map: {}", shared::map::map().name);
    if admin_up {
        info!("Admin page (bots, map, tickets, restart): {admin}");
    }
    // The page fills in the digest and map itself when we serve it.
    let (url, public_url) = match web.serving {
        Some(at) => {
            let local = format!("http://localhost:{}/", at.port());
            let public = web.public_host.as_ref().map(|h| format!("https://{}:{}/", bracket(h), at.port()));
            info!("Play in the browser on this machine: {local}");
            match (&public, certificate.digest.is_some()) {
                (Some(p), true) => info!("Players on your network: {p}  (self-signed certificate: the browser warns once; click through)"),
                (Some(p), false) => info!("Players: {p}"),
                (None, _) => info!("Players: https://<the certificate's name>:{}/  (--public-host to print it)", at.port()),
            }
            info!(
                "Open TCP {} (the page) and UDP {} (the game) to players.",
                at.port(),
                args.port
            );
            (local, public)
        }
        None => {
            let url = format!("http://localhost:{}/#digest={digest}&map={map}", args.web_port);
            info!("Browser client: {url}  (needs `cd crates/client && trunk serve`)");
            (url, None)
        }
    };
    info!("Native client:  {native}");
    // Straight to the admin page when someone starts the server by hand (not when it restarts
    // itself on a new map: the page is already open, and follows).
    if admin_up
        && !args.no_open
        && std::io::stdout().is_terminal()
        && std::env::var_os(game_server::admin::RESTARTED_ENV).is_none()
    {
        game_server::admin::open_in_browser(&admin);
    }
    commands.insert_resource(game_server::admin::ServerInfo {
        game_port: args.port,
        browser_url: url.clone(),
        public_url,
        hosted: web.serving.is_some(),
        native_command: native,
        dev_api: dev_api.clone(),
    });
    println!("READY port={} dev_api={dev_api} admin={admin} digest={digest} map={map} protocol={:016x} url={url}", args.port, shared::PROTOCOL_ID);
}

/// An IPv6 address in brackets, for a URL.
fn bracket(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() }
}

/// A client started connecting: allow replicating entities to it.
fn on_new_link(trigger: On<Add<LinkOf>>, mut commands: Commands) {
    commands
        .entity(trigger.entity)
        .insert((ReplicationSender, Name::new("ClientLink")));
}

/// A client finished connecting: put it on the smaller team and give it a player at that team's base.
fn on_client_connected(trigger: On<Add<Connected>>, links: Query<&RemoteId, With<ClientOf>>, mut commands: Commands) {
    let Ok(remote) = links.get(trigger.entity) else {
        return;
    };
    let (link, peer) = (trigger.entity, remote.0);
    commands.queue(move |world: &mut World| {
        // About to restart on another map: no player here; the client tries again until the
        // new server answers.
        if world.contains_resource::<game_server::admin::PendingMapChange>() {
            info!("Client {peer:?} connected while changing map: no player until the restart");
            return;
        }
        let team = game_server::conquest::pick_team(world);
        let base = &shared::conquest::points()[shared::conquest::home_point(team)];
        let spawn = shared::conquest::spawn_spot(base, peer.to_bits());
        let entity = world
            .spawn((
                player_bundle(peer, spawn, team),
                Replicate::to_clients(NetworkTarget::All),
                PredictionTarget::to_clients(NetworkTarget::Single(peer)),
                InterpolationTarget::to_clients(NetworkTarget::AllExceptSingle(peer)),
                // Despawned automatically when this client disconnects.
                ControlledBy { owner: link, lifetime: default() },
            ))
            .id();
        info!("Client {peer:?} connected, joined {} as {entity:?}", team.name());
        let tick = world.resource::<LocalTimeline>().tick();
        world
            .resource_mut::<EventLog>()
            .push(tick, GameEvent::PlayerJoined { peer: peer_name(peer), entity: entity.to_bits(), team });
    });
}

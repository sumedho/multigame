//! Headless authoritative game server.
//!
//! `cargo run -p server -- --help` for options. It listens for WebTransport (QUIC) on UDP 5888 with
//! a self-signed certificate kept in `target/dev-cert` (reused across restarts, so the browser URL
//! stays the same). Once listening it prints one machine-readable line:
//!
//! ```text
//! READY port=5888 dev_api=http://127.0.0.1:5899 digest=ABCD... url=http://localhost:8090/#digest=ABCD...
//! ```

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
    /// Port the browser client is served on, for the printed URL.
    #[arg(long, default_value_t = 8090)]
    web_port: u16,
}

fn main() {
    let args = Args::parse();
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
        },
        conquest: ConquestSettings { tickets: args.tickets },
    });

    #[cfg(debug_assertions)]
    if args.dev_api_port != 0 {
        app.add_plugins(game_server::devapi::DevApiPlugin { port: args.dev_api_port });
    }
    if let Some(secs) = args.exit_after {
        app.add_systems(Update, move |time: Res<Time<Real>>, mut exit: MessageWriter<AppExit>| {
            if time.elapsed_secs() >= secs {
                exit.write(AppExit::Success);
            }
        });
    }

    app.insert_resource(args);
    app.add_systems(Startup, start_server);
    app.add_observer(on_new_link);
    app.add_observer(on_client_connected);
    app.add_observer(on_started);
    app.run();
}

#[derive(Resource)]
struct Digest(String);

fn start_server(args: Res<Args>, mut commands: Commands) {
    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string(), "::1".to_string()];
    sans.extend(args.sans.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    let (identity, digest) = game_server::cert::dev_identity(&args.cert_dir, &sans);

    let addr = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), args.port);
    let server = commands
        .spawn((
            Name::new("Server"),
            NetcodeServer::new(NetcodeConfig {
                protocol_id: shared::PROTOCOL_ID,
                private_key: shared::DEV_PRIVATE_KEY,
                ..default()
            }),
            LocalAddr(addr),
            WebTransportEndpoint { certificate: identity },
            Server,
        ))
        .id();
    info!("Certificate names {sans:?}, digest {digest}");
    // Before Start, so the READY observer can read it.
    commands.insert_resource(Digest(digest));
    commands.trigger(Start { entity: server });
}

/// Print the READY line once the server is actually listening.
fn on_started(_trigger: On<Add<Started>>, args: Res<Args>, digest: Res<Digest>) {
    let dev_api = if cfg!(debug_assertions) && args.dev_api_port != 0 {
        format!("http://127.0.0.1:{}", args.dev_api_port)
    } else {
        "off".to_string()
    };
    let url = format!("http://localhost:{}/#digest={}", args.web_port, digest.0);
    info!("Browser client: {url}");
    info!("Native client:  cargo run -p client -- 127.0.0.1:{}", args.port);
    println!("READY port={} dev_api={dev_api} digest={} url={url}", args.port, digest.0);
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

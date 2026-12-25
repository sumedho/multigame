//! The admin page: a web page served by the server for running it. It shows the match and who's
//! playing, and changes the settings while the server runs:
//!
//! - **bots**: how many (added to or taken off the smaller / bigger team straight away), their
//!   skill, whether they shoot, and how they move;
//! - **tickets**: from the next round (or now, with a restart);
//! - **restart the round**: fresh tickets and points, everything rebuilt, everyone home;
//! - **the map**: the map is fixed for the life of the process (the terrain, level and nav are
//!   built once from it), so the server tells clients the new map (they restart on it, see the
//!   client's `mapsync.rs`), then replaces itself with a fresh copy started on that map with
//!   the current settings (`exec`, so the terminal and process id stay the same).
//!
//! It's on `127.0.0.1:5890` by default (`--admin-port`, 0 turns it off), and opens in the
//! browser when the server is started from a terminal (`--no-open` not to). To reach it from other
//! machines, `--admin-bind 0.0.0.0` also needs `--admin-token`, which every API call must then
//! carry (`X-Admin-Token`; the page asks for it, or takes `#token=` in its URL).
//!
//! ```text
//! GET  /               the page
//! GET  /api/status     map, settings, match, players, server
//! POST /api/settings   {"bots":12,"bot_skill":3,"bots_shoot":true,"bots_move":"wander","tickets":300}
//! POST /api/round      start a new round now
//! POST /api/map        {"map":"atoll"}  restart the server on that map
//! ```
//!
//! The HTTP server runs on its own thread and hands each request to the game loop, which
//! answers it at the end of the frame (like the dev API).

use crate::bots::{Bot, BotSettings};
use crate::conquest::{ConquestSettings, NewRoundNow};
use bevy::prelude::*;
use core::net::IpAddr;
use lightyear::prelude::*;
use serde_json::{Value, json};
use shared::conquest::{ControlPoint, MatchState, PointState, Team};
use shared::map::MapName;
use shared::protocol::*;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Set in the environment of a server that restarted itself, so it carries on (e.g. appends to
/// the events log rather than starting it again).
pub const RESTARTED_ENV: &str = "MULTIGAME_RESTARTED";

/// How long clients get to hear about a new map before the server goes.
const MAP_CHANGE_WAIT: Duration = Duration::from_millis(1500);

pub const MAX_BOTS: usize = 64;
pub const MAX_TICKETS: u16 = 5000;

const PAGE: &str = include_str!("admin.html");

pub struct AdminPlugin {
    pub bind: IpAddr,
    pub port: u16,
    pub token: Option<String>,
}

/// About the server, for the page (filled in by the binary once it's listening).
#[derive(Resource, Clone, Default)]
pub struct ServerInfo {
    pub game_port: u16,
    /// The game in a browser on this machine.
    pub browser_url: String,
    /// The game page for other players (we serve it), when we know our address.
    pub public_url: Option<String>,
    /// Whether we serve the game page (otherwise `trunk serve` does).
    pub hosted: bool,
    pub native_command: String,
    pub dev_api: String,
}

/// The map the server is about to restart on, and when.
#[derive(Resource)]
pub struct PendingMapChange {
    pub map: String,
    pub at: Instant,
}

struct Request {
    method: String,
    path: String,
    body: String,
    reply: Sender<Reply>,
}

enum Reply {
    Json(u16, Value),
    Page,
}

#[derive(Resource)]
struct Inbox(Mutex<Receiver<Request>>);

#[derive(Resource)]
struct Started(Instant);

/// Present when the page is up (it may have been turned off, or its port taken).
#[derive(Resource)]
pub struct Listening;

/// Open `url` in the default browser (best effort).
pub fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    let opened = command
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = opened {
        info!("Couldn't open a browser ({e}): open {url} yourself");
    }
}

impl Plugin for AdminPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Started(Instant::now())).add_systems(Update, restart_for_new_map);
        if self.port == 0 {
            return;
        }
        if !self.bind.is_loopback() && self.token.as_deref().is_none_or(str::is_empty) {
            error!("Admin page not started: --admin-bind {} needs --admin-token", self.bind);
            return;
        }
        let addr = std::net::SocketAddr::new(self.bind, self.port);
        let server = match tiny_http::Server::http(addr) {
            Ok(s) => s,
            Err(e) => {
                error!("Admin page couldn't listen on {addr}: {e}");
                return;
            }
        };
        let (tx, rx) = channel::<Request>();
        let token = self.token.clone().filter(|t| !t.is_empty());
        std::thread::Builder::new()
            .name("admin".into())
            .spawn(move || serve(server, tx, token))
            .expect("failed to start the admin page thread");
        app.insert_resource(Inbox(Mutex::new(rx))).insert_resource(Listening).add_systems(Last, handle_requests);
    }
}

/// The page's address as printed (localhost when it's on every interface).
pub fn url(bind: IpAddr, port: u16) -> String {
    if port == 0 {
        return "off".into();
    }
    let host = if bind.is_unspecified() || bind.is_loopback() { "127.0.0.1".to_string() } else { bind.to_string() };
    format!("http://{host}:{port}")
}

fn serve(server: tiny_http::Server, tx: Sender<Request>, token: Option<String>) {
    for mut req in server.incoming_requests() {
        let mut body = String::new();
        let _ = req.as_reader().read_to_string(&mut body);
        let path = req.url().split('?').next().unwrap_or("/").to_string();
        let method = req.method().as_str().to_uppercase();
        let authorised = token.as_ref().is_none_or(|t| {
            req.headers().iter().any(|h| h.field.equiv("X-Admin-Token") && h.value.as_str() == t)
        });
        let reply = if path.starts_with("/api/") && !authorised {
            Reply::Json(401, json!({"ok": false, "error": "this server needs the admin token"}))
        } else {
            let (reply_tx, reply_rx) = channel();
            if tx.send(Request { method, path, body, reply: reply_tx }).is_err() {
                Reply::Json(503, json!({"ok": false, "error": "server shutting down"}))
            } else {
                reply_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or(Reply::Json(504, json!({"ok": false, "error": "game loop didn't answer"})))
            }
        };
        let (status, kind, text) = match reply {
            Reply::Json(status, v) => (status, "application/json", v.to_string()),
            Reply::Page => (200, "text/html; charset=utf-8", PAGE.to_string()),
        };
        let header = tiny_http::Header::from_bytes("Content-Type", kind).unwrap();
        let no_store = tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap();
        let response =
            tiny_http::Response::from_string(text).with_status_code(status).with_header(header).with_header(no_store);
        let _ = req.respond(response);
    }
}

fn handle_requests(world: &mut World) {
    let requests: Vec<Request> = {
        let inbox = world.resource::<Inbox>();
        let rx = inbox.0.lock().unwrap();
        rx.try_iter().collect()
    };
    for req in requests {
        let body = || serde_json::from_str::<Value>(&req.body).map_err(|e| format!("bad JSON: {e}"));
        let result = match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/" | "/index.html") => {
                let _ = req.reply.send(Reply::Page);
                continue;
            }
            ("GET", "/api/status") => Ok(()),
            ("POST", "/api/settings") => body().and_then(|b| apply_settings(world, &b)),
            ("POST", "/api/round") => {
                restart_round(world);
                Ok(())
            }
            ("POST", "/api/map") => body().and_then(|b| {
                let map = b.get("map").and_then(Value::as_str).ok_or("no \"map\"")?;
                change_map(world, map)
            }),
            _ => Err(format!("no route {} {}", req.method, req.path)),
        };
        let reply = match result {
            Ok(()) => Reply::Json(200, status(world)),
            Err(e) => Reply::Json(400, json!({"ok": false, "error": e})),
        };
        let _ = req.reply.send(reply);
    }
}

/// Apply settings from the page. Every field is optional; nothing changes unless all are valid.
pub fn apply_settings(world: &mut World, b: &Value) -> Result<(), String> {
    let num = |key: &str| b.get(key).map(|v| v.as_u64().ok_or(format!("{key} must be a whole number")));
    let bots = num("bots").transpose()?;
    let skill = num("bot_skill").transpose()?;
    let tickets = num("tickets").transpose()?;
    let shoot = b.get("bots_shoot").map(|v| v.as_bool().ok_or("bots_shoot must be true or false")).transpose()?;
    let strafe = match b.get("bots_move").map(|v| v.as_str()) {
        None => None,
        Some(Some("wander")) => Some(false),
        Some(Some("strafe")) => Some(true),
        Some(_) => return Err("bots_move must be \"wander\" or \"strafe\"".into()),
    };
    if bots.is_some_and(|n| n as usize > MAX_BOTS) {
        return Err(format!("at most {MAX_BOTS} bots"));
    }
    if skill.is_some_and(|s| !(1..=5).contains(&s)) {
        return Err("bot skill is 1 to 5".into());
    }
    if tickets.is_some_and(|t| t == 0 || t > MAX_TICKETS as u64) {
        return Err(format!("tickets are 1 to {MAX_TICKETS}"));
    }
    {
        let mut s = world.resource_mut::<BotSettings>();
        if let Some(skill) = skill {
            s.skill = skill as u8;
        }
        if let Some(shoot) = shoot {
            s.shoot = shoot;
        }
        if let Some(strafe) = strafe {
            s.strafe_only = strafe;
        }
    }
    if let Some(t) = tickets {
        world.resource_mut::<ConquestSettings>().tickets = t as u16;
    }
    if let Some(n) = bots {
        set_bot_count(world, n as usize);
    }
    Ok(())
}

/// Add or take away bots until there are `count`. New ones join the smaller team; ones taken
/// away come off the bigger team (counting people), so the teams stay even.
pub fn set_bot_count(world: &mut World, count: usize) {
    world.resource_mut::<BotSettings>().count = count;
    let mut bots = world.query_filtered::<(Entity, &Team), With<Bot>>();
    let mut have: Vec<(Entity, Team)> = bots.iter(world).map(|(e, t)| (e, *t)).collect();
    if have.len() < count {
        for _ in have.len()..count {
            crate::bots::spawn_bot(world, None);
        }
        info!("Admin: now {count} bot(s)");
        return;
    }
    if have.len() == count {
        return;
    }
    // Newest first.
    have.sort_by_key(|(e, _)| core::cmp::Reverse(e.to_bits()));
    let mut players = world.query_filtered::<&Team, With<PlayerId>>();
    let mut sizes = [0usize; 2];
    for team in players.iter(world) {
        sizes[team.index()] += 1;
    }
    while have.len() > count {
        let bigger = if sizes[Team::Ember.index()] >= sizes[Team::Cobalt.index()] { Team::Ember } else { Team::Cobalt };
        let i = have.iter().position(|(_, t)| *t == bigger).unwrap_or(0);
        let (entity, team) = have.remove(i);
        sizes[team.index()] -= 1;
        // (Logged as `PlayerLeft` by the events module.)
        world.despawn(entity);
    }
    info!("Admin: now {count} bot(s)");
}

/// Start a new round on the next tick.
pub fn restart_round(world: &mut World) {
    world.resource_mut::<NewRoundNow>().0 = true;
}

/// Tell clients the new map now, and restart the server on it shortly.
pub fn change_map(world: &mut World, map: &str) -> Result<(), String> {
    if shared::map::map_json(map).is_none() {
        let ids: Vec<&str> = shared::map::MAPS.iter().map(|(id, _)| *id).collect();
        return Err(format!("no map \"{map}\" (there's {})", ids.join(", ")));
    }
    if world.contains_resource::<PendingMapChange>() {
        return Err("already changing map".into());
    }
    if map == shared::map::selected() {
        return Err(format!("already on {map}"));
    }
    let mut names = world.query::<&mut MapName>();
    for mut name in names.iter_mut(world) {
        name.0 = map.to_string();
    }
    info!("Admin: changing map to {map}; restarting in {:.1} s", MAP_CHANGE_WAIT.as_secs_f32());
    world.insert_resource(PendingMapChange { map: map.to_string(), at: Instant::now() + MAP_CHANGE_WAIT });
    Ok(())
}

fn restart_for_new_map(
    pending: Option<Res<PendingMapChange>>,
    bots: Res<BotSettings>,
    conquest: Res<ConquestSettings>,
) {
    let Some(pending) = pending else { return };
    if Instant::now() < pending.at {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args = restart_args(&args, &pending.map, &bots, conquest.tickets);
    let Ok(exe) = std::env::current_exe() else {
        error!("Can't find this program to restart it");
        std::process::exit(1);
    };
    info!("Restarting: {} {}", exe.display(), args.join(" "));
    let mut command = std::process::Command::new(exe);
    command.args(&args).env(RESTARTED_ENV, "1");
    // The settings are all on the command line now, so the environment can't override them.
    for var in MANAGED.iter().map(|m| m.2) {
        command.env_remove(var);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Only returns if it failed. (Sockets are close-on-exec, so the ports are free for it.)
        let e = command.exec();
        error!("Couldn't restart: {e}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    match command.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => {
            error!("Couldn't restart: {e}");
            std::process::exit(1);
        }
    }
}

/// The settings the page manages: flag, whether it takes a value, environment variable.
const MANAGED: [(&str, bool, &str); 6] = [
    ("--map", true, "MAP"),
    ("--bots", true, "BOTS"),
    ("--bots-shoot", false, "BOTS_SHOOT"),
    ("--bot-skill", true, "BOT_SKILL"),
    ("--tickets", true, "TICKETS"),
    ("--bots-move", true, "BOTS_MOVE"),
];

/// The command line to start again with: the original, minus the managed settings, plus their
/// current values.
pub fn restart_args(original: &[String], map: &str, bots: &BotSettings, tickets: u16) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < original.len() {
        let arg = &original[i];
        match MANAGED.iter().find(|(flag, _, _)| arg == flag || arg.starts_with(&format!("{flag}="))) {
            Some((flag, takes_value, _)) => i += if *takes_value && arg == flag { 2 } else { 1 },
            None => {
                out.push(arg.clone());
                i += 1;
            }
        }
    }
    out.extend(settings_args(map, bots, tickets));
    out
}

/// The managed settings as command-line flags.
pub fn settings_args(map: &str, bots: &BotSettings, tickets: u16) -> Vec<String> {
    let skill = if bots.skill == 0 { 3 } else { bots.skill };
    let mut out = vec![
        "--map".into(),
        map.into(),
        "--bots".into(),
        bots.count.to_string(),
        "--bot-skill".into(),
        skill.to_string(),
        "--tickets".into(),
        tickets.to_string(),
        "--bots-move".into(),
        if bots.strafe_only { "strafe" } else { "wander" }.into(),
    ];
    if bots.shoot {
        out.push("--bots-shoot".into());
    }
    out
}

/// Everything the page shows.
pub fn status(world: &mut World) -> Value {
    let bots = world.resource::<BotSettings>().clone();
    let tickets = world.resource::<ConquestSettings>().tickets;
    let map = shared::map::selected();
    let maps: Vec<Value> = shared::map::MAPS
        .iter()
        .map(|(id, json)| {
            let name = serde_json::from_str::<Value>(json)
                .ok()
                .and_then(|v| v.get("name").and_then(Value::as_str).map(String::from))
                .unwrap_or_else(|| id.to_string());
            json!({"id": id, "name": name})
        })
        .collect();

    let mut matches = world.query::<&MatchState>();
    let round = matches.iter(world).next().map(|m| {
        json!({
            "tickets": {"cobalt": m.tickets[Team::Cobalt.index()], "ember": m.tickets[Team::Ember.index()]},
            "winner": m.winner.map(Team::name),
            "restart_in": m.restart_in as f32 / 64.0,
        })
    });
    let mut point_q = world.query::<(&ControlPoint, &PointState)>();
    let mut points: Vec<(u8, Value)> = point_q
        .iter(world)
        .map(|(cp, s)| {
            let def = cp.def();
            (
                cp.0,
                json!({
                    "name": def.name.to_string(),
                    "owner": s.owner.map(Team::name),
                    "home": def.home.is_some(),
                    "capture": s.capture,
                    "contested": s.contested,
                }),
            )
        })
        .collect();
    points.sort_by_key(|p| p.0);

    let mut player_q =
        world.query::<(&PlayerName, &Team, &Score, &Health, Has<Bot>, Option<&shared::vehicle::Seated>)>();
    let mut players: Vec<Value> = player_q
        .iter(world)
        .map(|(name, team, score, health, bot, seated)| {
            json!({
                "name": name.0,
                "team": team.name(),
                "bot": bot,
                "kills": score.kills,
                "deaths": score.deaths,
                "points": score.points,
                "alive": health.is_alive(),
                "in_vehicle": seated.is_some(),
            })
        })
        .collect();
    players.sort_by(|a, b| b["points"].as_u64().cmp(&a["points"].as_u64()));
    let humans = players.iter().filter(|p| p["bot"] == false).count();

    let info = world.get_resource::<ServerInfo>().cloned().unwrap_or_default();
    let uptime = world.get_resource::<Started>().map_or(0.0, |s| s.0.elapsed().as_secs_f64());
    let pending = world.get_resource::<PendingMapChange>().map(|p| p.map.clone());
    let tick = world.resource::<LocalTimeline>().tick().0;
    json!({
        "ok": true,
        "map": map,
        "map_name": shared::map::map().name,
        "maps": maps,
        "changing_to": pending,
        "settings": {
            "bots": bots.count,
            "bot_skill": if bots.skill == 0 { 3 } else { bots.skill },
            "bots_shoot": bots.shoot,
            "bots_move": if bots.strafe_only { "strafe" } else { "wander" },
            "tickets": tickets,
        },
        "limits": {"bots": MAX_BOTS, "tickets": MAX_TICKETS},
        "round": round,
        "points": points.into_iter().map(|p| p.1).collect::<Vec<_>>(),
        "players": players,
        "humans": humans,
        "server": {
            "game_port": info.game_port,
            "browser_url": info.browser_url,
            "public_url": info.public_url,
            "hosted": info.hosted,
            "native_command": info.native_command,
            "dev_api": info.dev_api,
            "uptime": uptime,
            "tick": tick,
            "command": settings_args(map, &bots, tickets).join(" "),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn restart_args_replace_the_managed_settings_and_keep_the_rest() {
        let bots = BotSettings { count: 12, shoot: false, strafe_only: false, seed: 0, skill: 4 };
        let got = restart_args(
            &s(&["--port", "5966", "--bots", "3", "--bots-shoot", "--map=highlands", "--events", "e.jsonl", "--tickets=50"]),
            "atoll",
            &bots,
            300,
        );
        assert_eq!(
            got,
            s(&[
                "--port", "5966", "--events", "e.jsonl", "--map", "atoll", "--bots", "12", "--bot-skill", "4",
                "--tickets", "300", "--bots-move", "wander"
            ])
        );
    }

    #[test]
    fn the_page_is_served_from_the_binary() {
        assert!(PAGE.contains("/api/status"));
    }
}

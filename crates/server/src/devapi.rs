//! Dev API: a small JSON-over-HTTP interface for inspecting and poking a running server.
//! Debug builds only, and only on 127.0.0.1 (default port 5899; `--dev-api-port 0` disables it).
//!
//! ```text
//! GET  /health              {"ok":true,"tick":1234}
//! GET  /state               players, vehicles, projectiles, connected clients
//! GET  /events?since=SEQ    gameplay events after sequence number SEQ (see events.rs)
//! POST /cmd                 {"cmd": "...", ...}  (see `run_command` for the list)
//! ```
//!
//! Entities are referred to by their `id` from `/state` (`Entity::to_bits`).
//!
//! The HTTP server runs on its own thread and hands each request to the game loop, which answers
//! it at the end of the frame with full access to the world.

use crate::bots::{ScriptedInput, spawn_bot};
use crate::combat::{Damage, DamageQueue, DamageTarget};
use crate::events::{EventLog, peer_name};
use crate::vehicles::spawn_vehicle;
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::interpolation::prelude::InterpolationDelay;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use serde_json::{Value, json};
use shared::conquest::{ControlPoint, MatchState, PointState, Team};
use shared::protocol::*;
use shared::vehicle::{Seat, Seated, Vehicle, VehicleHealth, yaw_of};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

struct Request {
    method: String,
    path: String,
    query: String,
    body: String,
    reply: Sender<(u16, Value)>,
}

#[derive(Resource)]
struct Inbox(Mutex<Receiver<Request>>);

pub struct DevApiPlugin {
    pub port: u16,
}

impl Plugin for DevApiPlugin {
    fn build(&self, app: &mut App) {
        let addr = format!("127.0.0.1:{}", self.port);
        let server = match tiny_http::Server::http(&addr) {
            Ok(s) => s,
            Err(e) => {
                error!("Dev API couldn't listen on {addr}: {e}");
                return;
            }
        };
        let (tx, rx) = channel::<Request>();
        std::thread::Builder::new()
            .name("dev-api".into())
            .spawn(move || serve(server, tx))
            .expect("failed to start dev API thread");
        app.insert_resource(Inbox(Mutex::new(rx))).add_systems(Last, handle_requests);
        info!("Dev API on http://{addr} (GET /health /state /events, POST /cmd)");
    }
}

fn serve(server: tiny_http::Server, tx: Sender<Request>) {
    for mut req in server.incoming_requests() {
        let mut body = String::new();
        let _ = req.as_reader().read_to_string(&mut body);
        let url = req.url().to_string();
        let (path, query) = url.split_once('?').unwrap_or((&url, ""));
        let (reply_tx, reply_rx) = channel();
        let request = Request {
            method: req.method().as_str().to_uppercase(),
            path: path.to_string(),
            query: query.to_string(),
            body,
            reply: reply_tx,
        };
        let (status, value) = if tx.send(request).is_err() {
            (503, json!({"ok": false, "error": "server shutting down"}))
        } else {
            reply_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap_or((504, json!({"ok": false, "error": "game loop didn't answer"})))
        };
        let header = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
        let response = tiny_http::Response::from_string(value.to_string())
            .with_status_code(status)
            .with_header(header);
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
        let result = match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/health") => Ok(json!({"ok": true, "tick": tick(world)})),
            ("GET", "/state") => Ok(state(world)),
            ("GET", "/events") => Ok(events(world, &req.query)),
            ("POST", "/cmd") => serde_json::from_str::<Value>(&req.body)
                .map_err(|e| format!("bad JSON: {e}"))
                .and_then(|cmd| run_command(world, &cmd)),
            _ => Err(format!("no route {} {}", req.method, req.path)),
        };
        let reply = match result {
            Ok(v) => (200, v),
            Err(e) => (400, json!({"ok": false, "error": e})),
        };
        let _ = req.reply.send(reply);
    }
}

fn tick(world: &World) -> u32 {
    world.resource::<LocalTimeline>().tick().0
}

fn v3(v: Vec3) -> Value {
    json!([round(v.x), round(v.y), round(v.z)])
}

/// Three decimal places, rounded in f64 so the JSON doesn't show f32 noise like 38.183998107910156.
fn round(x: f32) -> f64 {
    (x as f64 * 1000.0).round() / 1000.0
}

fn state(world: &mut World) -> Value {
    let mut players = Vec::new();
    let mut q = world.query::<(
        Entity,
        &PlayerId,
        &PlayerName,
        &Position,
        &Velocity,
        &Look,
        &Health,
        &Weapon,
        &Score,
        &Team,
        &shared::classes::Class,
        &shared::classes::Gadget,
        Option<&Seated>,
        Option<&crate::bots::Bot>,
        Option<&ScriptedInput>,
    )>();
    for (e, id, name, pos, vel, look, health, weapon, score, team, class, gadget, seated, bot, scripted) in q.iter(world) {
        players.push(json!({
            "id": e.to_bits(),
            "peer": peer_name(id.0),
            "name": name.0,
            "team": team.name(),
            "class": class.name(),
            "gadget": {"charges": gadget.charges, "fuel": gadget.fuel},
            "weapon": weapon.kind.spec().name,
            "bot": bot.is_some(),
            "brain": bot.map(|b| json!({
                "role": format!("{:?}", b.role),
                "goal": shared::conquest::points()[b.goal].name.to_string(),
                "engaged": b.engaged,
                "mood": b.mood(),
                "following": b.following.map(|p| p.to_bits()),
                "ride": b.ride.map(|v| v.to_bits()),
                "resupplying": b.resupplying,
            })),
            "scripted": scripted.is_some(),
            "pos": v3(pos.0),
            "vel": v3(vel.0),
            "yaw": round(look.yaw),
            "pitch": round(look.pitch),
            "hp": health.hp,
            "alive": health.is_alive(),
            "respawn_in_ticks": health.respawn_in,
            "ammo": weapon.ammo,
            "reserve": weapon.reserve,
            "reloading": weapon.is_reloading(),
            "score": score.points,
            "kills": score.kills,
            "deaths": score.deaths,
            "seat": seated.map(|s| json!({"vehicle": s.vehicle.to_bits(), "seat": seat_name(s.seat)})),
        }));
    }

    let mut vehicles = Vec::new();
    let mut q = world.query_filtered::<(
        Entity,
        &Vehicle,
        &VehicleHealth,
        &av::Position,
        &av::Rotation,
        &av::LinearVelocity,
        &shared::vehicle::VehicleWeapon,
        Option<&shared::vehicle::MissileRack>,
    ), With<Vehicle>>();
    for (e, kind, hull, pos, rot, vel, gun, rack) in q.iter(world) {
        vehicles.push(json!({
            "id": e.to_bits(),
            "kind": format!("{kind:?}"),
            "hull": hull.0,
            "gun": {"ammo": gun.ammo, "heat": gun.heat, "overheated": gun.overheated},
            "missiles": rack.map(|r| r.ammo),
            "pos": v3(pos.0),
            "yaw": round(yaw_of(rot.0)),
            "upright": round((rot.0 * Vec3::Y).y),
            "vel": v3(vel.0),
            "speed": round(vel.0.length()),
        }));
    }

    let mut clients = Vec::new();
    let mut q = world.query_filtered::<(Entity, &RemoteId, Option<&InterpolationDelay>), With<ClientOf>>();
    for (e, remote, delay) in q.iter(world) {
        clients.push(json!({
            "link": e.to_bits(),
            "peer": peer_name(remote.0),
            "interpolation_delay_ticks": delay.map(|d| {
                let (t, frac) = d.tick_and_overstep(Tick(1000));
                round(1000.0 - t.0 as f32 - frac) as f32
            }),
        }));
    }

    let projectiles = world.query::<&crate::combat::Projectile>().iter(world).count();
    let mut points: Vec<(u8, Value)> = world
        .query::<(&ControlPoint, &PointState)>()
        .iter(world)
        .map(|(cp, st)| {
            let def = cp.def();
            (cp.0, json!({
                "name": def.name.to_string(),
                "pos": v3(def.pos),
                "owner": st.owner.map(Team::name),
                "capture": round(st.capture),
                "contested": st.contested,
                "home": def.home.map(Team::name),
            }))
        })
        .collect();
    points.sort_by_key(|p| p.0);
    let match_state = world.query::<&MatchState>().iter(world).next().map(|m| {
        json!({
            "tickets": {"Cobalt": m.tickets[0], "Ember": m.tickets[1]},
            "winner": m.winner.map(Team::name),
            "restart_in_ticks": m.restart_in,
        })
    });
    json!({
        "ok": true,
        "tick": tick(world),
        "map": {"name": shared::map::map().name, "test_range": v3(shared::map::test_range())},
        "match": match_state,
        "rubble": world.query::<&shared::level::Rubble>().iter(world).next().map_or(0, |r| r.count()),
        "health_packs_taken": world
            .query::<&shared::supply::SupplyState>()
            .iter(world)
            .next()
            .map_or(0, |s| s.taken.count_ones()),
        "pouches": world.query_filtered::<(), With<shared::supply::AmmoPouch>>().iter(world).count(),
        "points": points.into_iter().map(|p| p.1).collect::<Vec<_>>(),
        "players": players,
        "vehicles": vehicles,
        "projectiles_in_flight": projectiles,
        "clients": clients,
    })
}

fn events(world: &World, query: &str) -> Value {
    let since: u64 = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == "since")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let log = world.resource::<EventLog>();
    let events: Vec<Value> = log.since(since).map(|r| serde_json::to_value(r).unwrap()).collect();
    json!({"ok": true, "tick": tick(world), "events": events})
}

fn seat_name(seat: Seat) -> &'static str {
    match seat {
        Seat::Driver => "driver",
        Seat::Gunner => "gunner",
        Seat::Weapons => "weapons",
    }
}

fn entity_arg(world: &World, cmd: &Value, key: &str) -> Result<Entity, String> {
    let bits = cmd.get(key).and_then(Value::as_u64).ok_or(format!("missing \"{key}\" (an id from /state)"))?;
    let e = Entity::try_from_bits(bits).ok_or(format!("\"{key}\" isn't a valid id"))?;
    world.get_entity(e).map_err(|_| format!("no entity {bits}"))?;
    Ok(e)
}

fn vec3_arg(cmd: &Value, key: &str) -> Result<Vec3, String> {
    let a = cmd.get(key).and_then(Value::as_array).ok_or(format!("missing \"{key}\": [x, y, z]"))?;
    let f = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x as f32).ok_or(format!("bad \"{key}\""));
    Ok(Vec3::new(f(0)?, f(1)?, f(2)?))
}

fn f32_arg(cmd: &Value, key: &str) -> Option<f32> {
    cmd.get(key).and_then(Value::as_f64).map(|x| x as f32)
}

fn input_arg(cmd: &Value) -> PlayerInput {
    let i = cmd.get("input").cloned().unwrap_or(json!({}));
    let num = |k: &str| i.get(k).and_then(Value::as_i64).unwrap_or(0).clamp(-1, 1) as i8;
    let flag = |k: &str| i.get(k).and_then(Value::as_bool).unwrap_or(false);
    let f = |k: &str| i.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    PlayerInput {
        forward: num("forward"),
        strafe: num("strafe"),
        jump: flag("jump"),
        sprint: flag("sprint"),
        fire: flag("fire"),
        reload: flag("reload"),
        interact: flag("interact"),
        spawn_at: i.get("spawn_at").and_then(Value::as_u64).unwrap_or(0) as u8,
        gadget: flag("gadget"),
        detonate: flag("detonate"),
        class_choice: i.get("class_choice").and_then(Value::as_u64).unwrap_or(0) as u8,
        slot: i.get("slot").and_then(Value::as_u64).unwrap_or(0) as u8,
        flares: flag("flares"),
        switch_seat: flag("switch_seat"),
        look: Look { yaw: f("yaw"), pitch: f("pitch") },
    }
}

/// Commands (all JSON objects with a "cmd" field):
///
/// - `teleport {id, pos}`: move a player or vehicle (stops it).
/// - `set_health {id, hp}` / `kill {id, from?}` (`from`: where the shot came from, for the way the body falls): a player.
/// - `set_hull {id, hull}`: a vehicle. 0 destroys it.
/// - `set_ammo {id, ammo?, reserve?}`: a player's magazine / spare rounds; or a vehicle gun's
///   rounds (`ammo`), `heat` (1000 = overheated) and `missiles` (the gunship's racks).
/// - `seat {id, vehicle, seat: "driver"|"gunner"|"weapons"}` / `unseat {id}` ("weapons" is the
///   gunship's front seat).
/// - `spawn_bot {pos?}` / `spawn_vehicle {pos, yaw?, kind?: "buggy"|"tank"|"gunship"|"wasp"}` / `despawn {id}`.
/// - `set_team {id, team: "Cobalt"|"Ember"}`: moves a player (respawns them at their new base).
/// - `set_class {id, class: "Assault"|"Engineer"|"Medic"|"Recon"}`: re-equips immediately.
/// - `set_tickets {team, tickets}`: e.g. to test the end of a round.
/// - `set_point {point: "A".."E", owner: "Cobalt"|"Ember"|null}`.
/// - `explode {at, radius?, damage?, push?, wreck?, by?}`: a blast (default: a tank shell's push and
///   wreck, no damage). `by` (a player id) is needed for damage.
/// - `input {id, input: {forward, strafe, jump, sprint, fire, reload, interact, slot, yaw, pitch}, ticks?}`:
///   drive a bot (or replace its AI). Without `ticks` it holds until `clear_input {id}`.
fn run_command(world: &mut World, cmd: &Value) -> Result<Value, String> {
    let name = cmd.get("cmd").and_then(Value::as_str).ok_or("missing \"cmd\"")?;
    match name {
        "teleport" => {
            let e = entity_arg(world, cmd, "id")?;
            let pos = vec3_arg(cmd, "pos")?;
            let mut ent = world.entity_mut(e);
            if ent.contains::<Vehicle>() {
                ent.insert((av::Position(pos), av::LinearVelocity::ZERO, av::AngularVelocity::ZERO));
            } else {
                ent.get_mut::<Position>().ok_or("not a player or vehicle")?.0 = pos;
                if let Some(mut v) = ent.get_mut::<Velocity>() {
                    v.0 = Vec3::ZERO;
                }
            }
        }
        "set_health" => {
            let e = entity_arg(world, cmd, "id")?;
            let hp = cmd.get("hp").and_then(Value::as_u64).ok_or("missing \"hp\"")? as u16;
            let mut h = world.get_mut::<Health>(e).ok_or("not a player")?;
            if !h.is_alive() {
                return Err("player is dead".into());
            }
            h.hp = hp.clamp(1, shared::weapon::MAX_HEALTH);
        }
        "kill" => {
            let e = entity_arg(world, cmd, "id")?;
            world.get::<Health>(e).ok_or("not a player")?;
            // Where the shot came from (the body falls away from it); by default nowhere.
            let from = vec3_arg(cmd, "from").ok().or(world.get::<Position>(e).map(|p| p.0)).unwrap_or(Vec3::ZERO);
            world.resource_mut::<DamageQueue>().0.push(Damage {
                attacker: e,
                target: DamageTarget::Player(e),
                amount: u16::MAX,
                cause: KillCause::Plasma,
                from,
                shot: None,
            });
        }
        "set_ammo" => {
            let e = entity_arg(world, cmd, "id")?;
            let n = |k: &str| cmd.get(k).and_then(Value::as_u64).map(|v| v as u16);
            if let (Some(m), Some(mut rack)) = (n("missiles"), world.get_mut::<shared::vehicle::MissileRack>(e)) {
                rack.ammo = m.min(shared::vehicle::MISSILE_RACK);
            }
            if let Some(mut gun) = world.get_mut::<shared::vehicle::VehicleWeapon>(e) {
                if let Some(a) = n("ammo") {
                    gun.ammo = a;
                }
                if let Some(h) = n("heat") {
                    gun.heat = h.min(shared::vehicle::HEAT_MAX);
                    gun.overheated = gun.heat == shared::vehicle::HEAT_MAX;
                }
            } else {
                let mut w = world.get_mut::<Weapon>(e).ok_or("not a player or vehicle")?;
                if let Some(a) = n("ammo") {
                    w.ammo = a.min(w.kind.spec().magazine);
                }
                if let Some(r) = n("reserve") {
                    w.reserve = r.min(w.kind.spec().max_reserve());
                }
            }
        }
        "set_hull" => {
            let e = entity_arg(world, cmd, "id")?;
            let hull = cmd.get("hull").and_then(Value::as_u64).ok_or("missing \"hull\"")? as u16;
            let current = world.get::<VehicleHealth>(e).ok_or("not a vehicle")?.0;
            if hull == 0 {
                // Destroy it through the normal damage path, so occupants die and events fire.
                world.resource_mut::<DamageQueue>().0.push(Damage {
                    attacker: e,
                    target: DamageTarget::Vehicle(e),
                    amount: current,
                    cause: KillCause::Explosion,
                    from: Vec3::ZERO,
                    shot: None,
                });
            } else {
                world.get_mut::<VehicleHealth>(e).unwrap().0 = hull;
            }
        }
        "seat" => {
            let e = entity_arg(world, cmd, "id")?;
            let vehicle = entity_arg(world, cmd, "vehicle")?;
            world.get::<Vehicle>(vehicle).ok_or("\"vehicle\" isn't a vehicle")?;
            let seat = match cmd.get("seat").and_then(Value::as_str).unwrap_or("driver") {
                "driver" => Seat::Driver,
                "gunner" => Seat::Gunner,
                "weapons" => Seat::Weapons,
                other => return Err(format!("unknown seat {other}")),
            };
            let mut q = world.query::<&Seated>();
            if q.iter(world).any(|s| s.vehicle == vehicle && s.seat == seat) {
                return Err("seat taken".into());
            }
            world.entity_mut(e).insert(Seated { vehicle, seat });
        }
        "unseat" => {
            let e = entity_arg(world, cmd, "id")?;
            world.entity_mut(e).remove::<Seated>();
        }
        "spawn_bot" => {
            let e = spawn_bot(world, vec3_arg(cmd, "pos").ok());
            return Ok(json!({"ok": true, "id": e.to_bits()}));
        }
        "spawn_vehicle" => {
            let pos = vec3_arg(cmd, "pos")?;
            let yaw = f32_arg(cmd, "yaw").unwrap_or(0.0);
            let kind = match cmd.get("kind").and_then(Value::as_str).unwrap_or("buggy").to_ascii_lowercase().as_str() {
                "buggy" => Vehicle::Buggy,
                "tank" => Vehicle::Tank,
                "gunship" => Vehicle::Gunship,
                "bike" | "wasp" => Vehicle::Bike,
                other => return Err(format!("unknown vehicle kind {other}")),
            };
            let mut commands = world.commands();
            let e = spawn_vehicle(&mut commands, kind, pos + Vec3::Y * (kind.half().y + 0.3), yaw);
            world.flush();
            return Ok(json!({"ok": true, "id": e.to_bits()}));
        }
        "despawn" => {
            let e = entity_arg(world, cmd, "id")?;
            world.despawn(e);
        }
        "input" => {
            let e = entity_arg(world, cmd, "id")?;
            if world.get::<lightyear::prelude::input::native::ActionState<PlayerInput>>(e).is_none() {
                return Err("not a player".into());
            }
            if world.get::<ControlledBy>(e).is_some() {
                return Err("that player is controlled by a connected client".into());
            }
            let ticks = cmd.get("ticks").and_then(Value::as_u64).map(|t| t as u32);
            world.entity_mut(e).insert(ScriptedInput { input: input_arg(cmd), ticks });
        }
        "set_team" => {
            let e = entity_arg(world, cmd, "id")?;
            let team = team_arg(cmd, "team")?.ok_or("missing \"team\"")?;
            let id = world.get::<PlayerId>(e).ok_or("not a player")?.0;
            world.entity_mut(e).insert((team, PlayerColor(team.player_color(id.to_bits())), Health { hp: 0, respawn_in: 1 }));
            world.entity_mut(e).remove::<Seated>();
        }
        "set_class" => {
            let e = entity_arg(world, cmd, "id")?;
            let name = cmd.get("class").and_then(Value::as_str).ok_or("missing \"class\"")?;
            let class = shared::classes::Class::ALL
                .into_iter()
                .find(|c| c.name().eq_ignore_ascii_case(name))
                .ok_or("unknown class")?;
            world.get::<PlayerId>(e).ok_or("not a player")?;
            world.entity_mut(e).insert((class, Weapon::new(class.weapon()), Loadout::for_class(class), shared::classes::Gadget::for_class(class)));
        }
        "set_tickets" => {
            let team = team_arg(cmd, "team")?.ok_or("missing \"team\"")?;
            let n = cmd.get("tickets").and_then(Value::as_u64).ok_or("missing \"tickets\"")? as u16;
            let mut q = world.query::<&mut MatchState>();
            let mut m = q.single_mut(world).map_err(|_| "no match")?;
            if n == 0 {
                let current = m.tickets[team.index()];
                m.lose_tickets(team, current);
            } else {
                m.tickets[team.index()] = n;
                m.full = m.full.max(n);
            }
        }
        "set_point" => {
            let name = cmd.get("point").and_then(Value::as_str).and_then(|s| s.chars().next()).ok_or("missing \"point\"")?;
            let owner = team_arg(cmd, "owner")?;
            let mut q = world.query::<(&ControlPoint, &mut PointState)>();
            let (_, mut st) = q.iter_mut(world).find(|(cp, _)| cp.def().name == name).ok_or("no such point")?;
            st.owner = owner;
            st.capture = owner.map_or(0.0, Team::sign);
        }
        "explode" => {
            let at = vec3_arg(cmd, "at")?;
            let damage = cmd.get("damage").and_then(Value::as_u64).unwrap_or(0) as u16;
            let attacker = match cmd.get("by") {
                Some(_) => entity_arg(world, cmd, "by")?,
                None if damage == 0 => Entity::PLACEHOLDER,
                None => return Err("damage needs \"by\"".into()),
            };
            let shell = shared::weapon::ShotKind::Shell.spec();
            world.resource_mut::<crate::combat::Explosions>().0.push(crate::combat::Explosion {
                at,
                radius: f32_arg(cmd, "radius").unwrap_or(shell.splash_radius),
                player_damage: damage,
                vehicle_damage: damage,
                attacker,
                cause: KillCause::Shell,
                exclude: None,
                push: f32_arg(cmd, "push").unwrap_or(shell.push),
                wreck: cmd.get("wreck").and_then(Value::as_u64).map_or(shell.wreck, |w| w as u16),
                shot: None,
            });
        }
        "clear_input" => {
            let e = entity_arg(world, cmd, "id")?;
            world.entity_mut(e).remove::<ScriptedInput>();
        }
        other => return Err(format!("unknown cmd {other}")),
    }
    Ok(json!({"ok": true}))
}

fn team_arg(cmd: &Value, key: &str) -> Result<Option<Team>, String> {
    match cmd.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_str() {
            Some("Cobalt") | Some("cobalt") => Ok(Some(Team::Cobalt)),
            Some("Ember") | Some("ember") => Ok(Some(Team::Ember)),
            _ => Err(format!("\"{key}\" should be \"Cobalt\" or \"Ember\"")),
        },
    }
}

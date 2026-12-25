//! Machine-readable gameplay events.
//!
//! Every notable thing that happens (connections, vehicle entry, hits, kills, respawns...) is
//! recorded as a [`GameEvent`] with a sequence number and the server tick. They're kept in memory
//! (for the dev API's `/events` and for simulation tests) and, with `--events <path>`, appended to a
//! JSON-lines file, so tools and agents can assert on what happened instead of grepping logs.

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::Serialize;
use shared::conquest::Team;
use shared::protocol::{KillCause, PlayerId};
use shared::classes::Class;
use shared::vehicle::{Seat, Vehicle};
use shared::weapon::ShotKind;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// How many events stay in memory.
const KEEP: usize = 10_000;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameEvent {
    PlayerJoined { peer: String, entity: u64, team: Team },
    PlayerLeft { peer: String },
    BotSpawned { peer: String, entity: u64, team: Team },
    TeamChanged { peer: String, team: Team },
    NameSet { peer: String, name: String },
    EnteredVehicle { peer: String, vehicle: u64, kind: Vehicle, seat: Seat },
    ExitedVehicle { peer: String, vehicle: u64 },
    PlayerHit { attacker: String, victim: String, damage: u16, cause: KillCause, hp_left: u16 },
    /// `distance`: metres between the two (0 if there's no attacker). `at`: where the victim died;
    /// `from`: where the killer was. For heatmaps. `weapon`: the shot that did it (if it was one);
    /// the classes and the victim's team are for balance reports.
    PlayerKilled {
        killer: String,
        victim: String,
        cause: KillCause,
        distance: f32,
        at: [f32; 3],
        from: Option<[f32; 3]>,
        weapon: Option<ShotKind>,
        killer_class: Option<Class>,
        victim_class: Class,
        victim_team: Team,
    },
    PlayerRespawned { peer: String, pos: [f32; 3] },
    VehicleHit { attacker: String, vehicle: u64, damage: u16, hull_left: u16 },
    /// `cause`: `Crash` when it flew into something (`by` is then its own pilot).
    VehicleDestroyed { vehicle: u64, kind: Vehicle, by: String, cause: KillCause },
    VehicleSpawned { vehicle: u64, pos: [f32; 3] },
    /// An engineer fired a homing missile at a locked-on aircraft.
    MissileFired { peer: String, target: u64 },
    /// A missile lost its target: to flares, or by being out-turned (or the target's gone).
    MissileLost { target: u64, flares: bool },
    /// A pilot dropped flares.
    FlaresDropped { peer: String, kind: Vehicle },
    /// A blast destroyed `blocks` pieces of walls, bridges, crates or sandbags.
    StructureDamaged { by: String, blocks: u32, at: [f32; 3] },
    /// Marked something for their team (`what`: "ENEMY TANK", "ATTACK B", "HERE"...).
    Pinged { peer: String, what: String },
    /// Took a health pack or someone's dropped ammo pouch.
    PickedUp { peer: String, item: String },
    /// Got a magazine from an ammo crate (`from: "crate"`) or a medic (`"medic"`).
    Resupplied { peer: String, from: String },
    /// Earned points (see `ScoreReason`).
    Scored { peer: String, reason: shared::protocol::ScoreReason, points: u16 },
    PointCaptured { point: char, team: Team },
    PointNeutralized { point: char, lost_by: Team },
    RoundEnded { winner: Team, tickets: [u16; 2] },
    RoundStarted,
}

#[derive(Serialize, Clone, Debug)]
pub struct EventRecord {
    pub seq: u64,
    pub tick: u32,
    #[serde(flatten)]
    pub event: GameEvent,
}

#[derive(Resource, Default)]
pub struct EventLog {
    records: VecDeque<EventRecord>,
    next_seq: u64,
    file: Option<BufWriter<File>>,
}

impl EventLog {
    /// Also append every event to a JSON-lines file at `path` (truncated first).
    pub fn with_file(path: &Path) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A server restarting itself on another map (the admin page) carries on the same log.
        let file = if std::env::var_os(crate::admin::RESTARTED_ENV).is_some() {
            File::options().create(true).append(true).open(path)?
        } else {
            File::create(path)?
        };
        Ok(Self { file: Some(BufWriter::new(file)), ..default() })
    }

    pub fn push(&mut self, tick: Tick, event: GameEvent) {
        self.next_seq += 1;
        let record = EventRecord { seq: self.next_seq, tick: tick.0, event };
        if let Some(file) = &mut self.file {
            // Low volume, so flush every line: a crashed or killed server still leaves a full log.
            let _ = serde_json::to_writer(&mut *file, &record);
            let _ = file.write_all(b"\n");
            let _ = file.flush();
        }
        self.records.push_back(record);
        while self.records.len() > KEEP {
            self.records.pop_front();
        }
    }

    /// Events with a sequence number greater than `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &EventRecord> {
        self.records.iter().filter(move |r| r.seq > seq)
    }

    pub fn all(&self) -> impl Iterator<Item = &EventRecord> {
        self.records.iter()
    }
}

/// Stable, readable peer names for events and the dev API: `client:<id>` or `bot:<n>`.
pub fn peer_name(peer: PeerId) -> String {
    match peer {
        PeerId::Netcode(id) => format!("client:{id}"),
        PeerId::Local(id) => format!("bot:{id}"),
        other => format!("{other:?}"),
    }
}

/// Peer name of a player entity, or "unknown".
pub fn name_of(players: &Query<&PlayerId>, e: Entity) -> String {
    players.get(e).map(|p| peer_name(p.0)).unwrap_or_else(|_| "unknown".into())
}

pub fn v3(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

pub struct EventsPlugin;

impl Plugin for EventsPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<EventLog>() {
            app.init_resource::<EventLog>();
        }
        app.add_observer(on_player_removed);
    }
}

fn on_player_removed(
    trigger: On<Remove<PlayerId>>,
    players: Query<&PlayerId>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    if let Ok(id) = players.get(trigger.entity) {
        log.push(timeline.tick(), GameEvent::PlayerLeft { peer: peer_name(id.0) });
    }
}

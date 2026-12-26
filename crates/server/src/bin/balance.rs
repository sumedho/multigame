//! Balance runs: many bot matches simulated in-process (the real server game logic, no network,
//! much faster than real time), with a report of how they went, averaged over the matches with an
//! error bar, and compared with the previous run.
//!
//! ```sh
//! cargo run -p server --bin balance                       # 12 matches, 16 bots, 10 simulated minutes
//! cargo run -p server --bin balance -- --matches 24 --tune shot.smg.body_damage=10
//! cargo run -p server --bin balance -- --map atoll        # another map (target/balance-atoll/)
//! cargo run -p server --bin balance -- --map atoll --picture   # just draw the map
//! ```
//!
//! Writes to `target/balance/` (`target/balance-<map>/` for other maps): `report.txt` / `report.json` (the previous run's are kept as
//! `*.prev.*` and compared against), `events.jsonl` and `samples.jsonl` (every match, for the
//! editor's heatmaps: Overlay > source "balance run"), and `match-N.jsonl` per match.
//!
//! Bots aren't people (they don't snipe from range or use vehicles well), so treat the numbers as
//! "what changed" between runs more than as the truth about the game.

use bevy::prelude::*;
use clap::Parser;
use game_server::GamePlugin;
use game_server::bots::BotSettings;
use game_server::conquest::ConquestSettings;
use game_server::events::{EventLog, EventRecord, GameEvent};
use game_server::sim::Sim;
use serde::{Deserialize, Serialize};
use shared::classes::Class;
use shared::conquest::{MatchState, Team};
use shared::protocol::{Health, KillCause, Position};
use shared::vehicle::Vehicle;
use shared::weapon::ShotKind;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Parser, Debug)]
#[command(about = "Simulate bot matches and report on balance")]
struct Args {
    /// How many matches.
    #[arg(long, default_value_t = 12)]
    matches: u32,
    #[arg(long, default_value_t = 16)]
    bots: usize,
    /// Simulated minutes per match, at most (a match also ends when a team wins the round).
    #[arg(long, default_value_t = 10.0)]
    minutes: f32,
    #[arg(long, default_value_t = shared::conquest::DEFAULT_TICKETS)]
    tickets: u16,
    /// Balance overrides, `key=value` (repeatable): e.g. `shot.smg.body_damage=10`,
    /// `weapon.marksman.fire_interval=28`. See `shared::tuning`.
    #[arg(long)]
    tune: Vec<String>,
    /// First match's seed (match i gets seed + i).
    #[arg(long, default_value_t = 1)]
    seed: u32,
    /// Bot skill, 1 to 5.
    #[arg(long, default_value_t = 3)]
    bot_skill: u8,
    /// Matches run in parallel (default: half the CPUs).
    #[arg(long)]
    threads: Option<usize>,
    /// Output directory (default `target/balance`, or `target/balance-<map>` for other maps).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Which map (see `shared::map::MAPS`).
    #[arg(long, default_value = "highlands")]
    map: String,
    /// Just draw the map (`map.png`: ground, water, blocks, points, vehicles) and stop.
    #[arg(long)]
    picture: bool,
    /// Fail (exit 1) if the results are out of their healthy ranges (see `CHECKS`): for CI, or
    /// after a change, to catch a broken map or bots.
    #[arg(long)]
    check: bool,
}

/// One position sample (the editor's traffic heatmap reads `players[].pos` / `alive`).
#[derive(Serialize)]
struct Sample {
    matched: u32,
    t: f32,
    players: Vec<SamplePlayer>,
}

#[derive(Serialize)]
struct SamplePlayer {
    pos: [f32; 3],
    alive: bool,
    team: Team,
    /// In a tank or a buggy (parked short of a point, covering it, isn't stuck).
    #[serde(skip)]
    armed: bool,
    /// A bot with someone in its sights: holding still in cover to shoot isn't being stuck.
    #[serde(skip)]
    fighting: bool,
}

struct MatchResult {
    index: u32,
    secs: f32,
    winner: Option<Team>,
    tickets: [u16; 2],
    events: Vec<EventRecord>,
    samples: Vec<Sample>,
}

fn run_match(args: &Args, index: u32) -> MatchResult {
    let mut sim = Sim::with(GamePlugin {
        bots: BotSettings { count: args.bots, shoot: true, strafe_only: false, seed: args.seed + index, skill: args.bot_skill },
        conquest: ConquestSettings { tickets: args.tickets },
    });
    // Matches already run in parallel; each one's own scheduler running systems in parallel too
    // just fights over the shared thread pools (most of the time went on that).
    for (_, schedule) in sim.world().resource_mut::<Schedules>().iter_mut() {
        schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
    }
    let hz = shared::FIXED_TIMESTEP_HZ as u32;
    let max_ticks = (args.minutes * 60.0) as u32 * hz;
    let (mut events, mut samples, mut seen) = (Vec::new(), Vec::new(), 0u64);
    let mut ticks = 0;
    let mut winner = None;
    while ticks < max_ticks {
        sim.step(hz);
        ticks += hz;
        // Collect events as we go (the log only keeps the most recent ones).
        let log = sim.world().resource::<EventLog>();
        for r in log.since(seen) {
            events.push(r.clone());
        }
        seen = events.last().map_or(seen, |r| r.seq);
        let world = sim.world();
        let mut query = world.query::<(&Position, &Health, &Team, Option<&shared::vehicle::Seated>, Option<&game_server::bots::Bot>)>();
        let world: &World = world;
        let players = query
            .iter(world)
            .map(|(p, h, t, seat, bot)| SamplePlayer {
                pos: [p.0.x, p.0.y, p.0.z],
                alive: h.is_alive(),
                team: *t,
                armed: seat.is_some_and(|s| matches!(world.get::<Vehicle>(s.vehicle), Some(Vehicle::Tank | Vehicle::Buggy))),
                // (Watching where someone vanished, or in hiding: standing still on purpose.)
                fighting: bot.is_some_and(|b| b.fighting() || !b.mood().is_empty()),
            })
            .collect();
        samples.push(Sample { matched: index, t: ticks as f32 / hz as f32, players });
        if let Some(w) = sim.match_state().winner {
            winner = Some(w);
            break;
        }
    }
    let m: MatchState = sim.match_state();
    MatchResult { index, secs: ticks as f32 / hz as f32, winner, tickets: m.tickets, events, samples }
}

// ---------------------------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------------------------

/// Mean and standard error of per-match values.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
struct Stat {
    mean: f32,
    se: f32,
}

fn stat(values: &[f32]) -> Stat {
    let n = values.len() as f32;
    if n == 0.0 {
        return Stat::default();
    }
    let mean = values.iter().sum::<f32>() / n;
    let var = if n > 1.0 { values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / (n - 1.0) } else { 0.0 };
    Stat { mean, se: (var / n).sqrt() }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Report {
    matches: u32,
    tune: Vec<String>,
    /// Share of matches won by each team (unfinished ones count for neither).
    cobalt_wins: f32,
    ember_wins: f32,
    unfinished: f32,
    /// Simulated minutes per match.
    minutes: Stat,
    kills_per_minute: Stat,
    /// Kills per death, per class.
    class_kd: BTreeMap<String, Stat>,
    /// Share of all kills (%), and the median distance (m), per weapon.
    weapon_share: BTreeMap<String, Stat>,
    weapon_distance: BTreeMap<String, f32>,
    /// Kills per match by things other than weapons (roadkills, crashes, drowning...).
    other_causes: BTreeMap<String, Stat>,
    /// Per vehicle kind, per match: times boarded, times destroyed by the enemy, times lost
    /// otherwise (abandoned, crashed), kills made with it.
    vehicles: BTreeMap<String, [Stat; 4]>,
    captures_per_match: Stat,
    /// Anti-aircraft, per match: missiles fired, missiles shaken off by flares, flares dropped.
    #[serde(default)]
    anti_air: [Stat; 3],
    /// Deaths within 5 s of spawning, as a share of deaths (%).
    spawn_deaths: Stat,
    median_life_secs: Stat,
    /// Share of the time (%) bots spend standing still away from the control points: stuck on
    /// something (or holding a post).
    #[serde(default)]
    stuck: Stat,
}

fn weapon_name(s: ShotKind) -> String {
    match s {
        ShotKind::Rifle => "rifle",
        ShotKind::Carbine => "carbine",
        ShotKind::Marksman => "marksman",
        ShotKind::Smg => "smg",
        ShotKind::Shell => "tank shell",
        ShotKind::Autocannon => "gunship cannon",
        ShotKind::Rocket => "rocket",
        ShotKind::Missile => "missile",
        ShotKind::Pulse => "wasp gun",
        ShotKind::Grenade => "grenade launcher",
        ShotKind::Coax => "tank machine gun",
        ShotKind::WingMissile => "gunship missile",
        ShotKind::Mounted => "buggy gun",
    }
    .to_string()
}

fn vehicle_name(v: Vehicle) -> String {
    v.spec().name.to_lowercase()
}

fn vehicle_of_weapon(s: ShotKind) -> Option<Vehicle> {
    match s {
        ShotKind::Shell => Some(Vehicle::Tank),
        ShotKind::Autocannon | ShotKind::WingMissile => Some(Vehicle::Gunship),
        ShotKind::Mounted => Some(Vehicle::Buggy),
        ShotKind::Pulse => Some(Vehicle::Bike),
        _ => None,
    }
}

fn report(args: &Args, results: &[MatchResult]) -> Report {
    let n = results.len() as f32;
    let mut r = Report { matches: results.len() as u32, tune: shared::tuning::describe(), ..default() };
    r.cobalt_wins = results.iter().filter(|m| m.winner == Some(Team::Cobalt)).count() as f32 / n;
    r.ember_wins = results.iter().filter(|m| m.winner == Some(Team::Ember)).count() as f32 / n;
    r.unfinished = results.iter().filter(|m| m.winner.is_none()).count() as f32 / n;
    r.minutes = stat(&results.iter().map(|m| m.secs / 60.0).collect::<Vec<_>>());

    let classes = Class::ALL;
    let weapons = [
        ShotKind::Rifle,
        ShotKind::Carbine,
        ShotKind::Marksman,
        ShotKind::Smg,
        ShotKind::Rocket,
        ShotKind::Missile,
        ShotKind::Shell,
        ShotKind::Autocannon,
        ShotKind::Pulse,
        ShotKind::Grenade,
        ShotKind::Coax,
        ShotKind::WingMissile,
        ShotKind::Mounted,
    ];
    let kinds = [Vehicle::Buggy, Vehicle::Tank, Vehicle::Gunship, Vehicle::Bike];
    let mut kpm = Vec::new();
    let mut class_kd: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut share: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut distance: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut other: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut vehicles: BTreeMap<String, [Vec<f32>; 4]> = BTreeMap::new();
    let (mut captures, mut spawn_deaths, mut lives) = (Vec::new(), Vec::new(), Vec::new());
    let mut anti_air: [Vec<f32>; 3] = Default::default();

    for m in results {
        let kills: Vec<&GameEvent> = m.events.iter().map(|e| &e.event).filter(|e| matches!(e, GameEvent::PlayerKilled { .. })).collect();
        kpm.push(kills.len() as f32 / (m.secs / 60.0));
        for class in classes {
            let (mut k, mut d) = (0, 0);
            for e in &kills {
                if let GameEvent::PlayerKilled { killer_class, victim_class, .. } = e {
                    k += (*killer_class == Some(class)) as u32;
                    d += (*victim_class == class) as u32;
                }
            }
            class_kd.entry(format!("{class:?}").to_lowercase()).or_default().push(k as f32 / d.max(1) as f32);
        }
        let total = kills.len().max(1) as f32;
        for w in weapons {
            let mine: Vec<f32> = kills
                .iter()
                .filter_map(|e| match e {
                    GameEvent::PlayerKilled { weapon: Some(s), distance, .. } if *s == w => Some(*distance),
                    _ => None,
                })
                .collect();
            share.entry(weapon_name(w)).or_default().push(100.0 * mine.len() as f32 / total);
            distance.entry(weapon_name(w)).or_default().extend(mine);
        }
        let mut causes: BTreeMap<String, f32> = BTreeMap::new();
        for e in &kills {
            if let GameEvent::PlayerKilled { weapon: None, cause, .. } = e {
                *causes.entry(format!("{cause:?}").to_lowercase()).or_default() += 1.0;
            }
        }
        for c in [KillCause::Grenade, KillCause::Charge, KillCause::Roadkill, KillCause::Crash, KillCause::Drowned, KillCause::Explosion] {
            let name = format!("{c:?}").to_lowercase();
            other.entry(name.clone()).or_default().push(causes.get(&name).copied().unwrap_or(0.0));
        }
        for kind in kinds {
            let boarded = m.events.iter().filter(|e| matches!(&e.event, GameEvent::EnteredVehicle { kind: k, .. } if *k == kind)).count();
            // By the enemy (a player, not a crash), or lost otherwise (crashed, or abandoned and
            // self-destructed).
            let destroyed = |by_enemy: bool| {
                m.events
                    .iter()
                    .filter(|e| {
                        matches!(&e.event, GameEvent::VehicleDestroyed { kind: k, by, cause, .. }
                            if *k == kind && (by.contains(':') && *cause != KillCause::Crash) == by_enemy)
                    })
                    .count()
            };
            let made = kills
                .iter()
                .filter(|e| matches!(e, GameEvent::PlayerKilled { weapon: Some(s), .. } if vehicle_of_weapon(*s) == Some(kind)))
                .count();
            let v = vehicles.entry(vehicle_name(kind)).or_default();
            for (i, x) in [boarded, destroyed(true), destroyed(false), made].into_iter().enumerate() {
                v[i].push(x as f32);
            }
        }
        captures.push(m.events.iter().filter(|e| matches!(e.event, GameEvent::PointCaptured { .. })).count() as f32);
        let count = |f: &dyn Fn(&GameEvent) -> bool| m.events.iter().filter(|e| f(&e.event)).count() as f32;
        anti_air[0].push(count(&|e| matches!(e, GameEvent::MissileFired { .. })));
        anti_air[1].push(count(&|e| matches!(e, GameEvent::MissileLost { flares: true, .. })));
        anti_air[2].push(count(&|e| matches!(e, GameEvent::FlaresDropped { .. })));

        // Lives: from each respawn to the next death of that player.
        let mut spawned: BTreeMap<&str, u32> = BTreeMap::new();
        let (mut quick, mut deaths, mut lengths) = (0, 0, Vec::new());
        for e in &m.events {
            match &e.event {
                GameEvent::PlayerRespawned { peer, .. } => {
                    spawned.insert(peer, e.tick);
                }
                GameEvent::PlayerKilled { victim, .. } => {
                    deaths += 1;
                    if let Some(t) = spawned.remove(victim.as_str()) {
                        let secs = (e.tick - t) as f32 / shared::FIXED_TIMESTEP_HZ as f32;
                        lengths.push(secs);
                        quick += (secs < 5.0) as u32;
                    }
                }
                _ => {}
            }
        }
        spawn_deaths.push(100.0 * quick as f32 / deaths.max(1) as f32);
        lives.push(median(lengths));
    }
    r.kills_per_minute = stat(&kpm);
    r.class_kd = class_kd.into_iter().map(|(k, v)| (k, stat(&v))).collect();
    r.weapon_share = share.into_iter().map(|(k, v)| (k, stat(&v))).collect();
    r.weapon_distance = distance.into_iter().map(|(k, v)| (k, median(v))).collect();
    r.other_causes = other.into_iter().map(|(k, v)| (k, stat(&v))).collect();
    r.vehicles = vehicles.into_iter().map(|(k, v)| (k, v.map(|x| stat(&x)))).collect();
    r.captures_per_match = stat(&captures);
    r.anti_air = anti_air.map(|v| stat(&v));
    r.spawn_deaths = stat(&spawn_deaths);
    r.median_life_secs = stat(&lives);
    r.stuck = stat(&results.iter().map(|m| stuck_spots(&m.samples).0).collect::<Vec<_>>());
    let _ = args;
    r
}

/// From a match's position samples (one a second): the share (%) of alive samples standing still
/// (moved less than 30 cm in the second) more than 8 m outside every control point's zone (25 m
/// for tanks and buggies, which park short of a point to cover it), not counting bots with an enemy in their
/// sights (they hold still in cover to shoot), and those places.
fn stuck_spots(samples: &[Sample]) -> (f32, Vec<Vec3>) {
    let points = shared::conquest::points();
    let (mut alive, mut spots) = (0u32, Vec::new());
    for w in samples.windows(2) {
        for (a, b) in w[0].players.iter().zip(&w[1].players) {
            if !(a.alive && b.alive) {
                continue;
            }
            alive += 1;
            let (pa, pb) = (Vec3::from(a.pos), Vec3::from(b.pos));
            let margin = if b.armed { 25.0 } else { 8.0 };
            let away = points.iter().all(|p| (p.pos - pb).xz().length() > p.radius + margin);
            if (pa - pb).xz().length() < 0.3 && away && !(a.fighting || b.fighting) {
                spots.push(pb);
            }
        }
    }
    (100.0 * spots.len() as f32 / alive.max(1) as f32, spots)
}

/// Healthy ranges for `--check`: (what, the value, low, high).
fn checks(r: &Report) -> Vec<(&'static str, f32, f32, f32)> {
    let finished = 1.0 - r.unfinished;
    let decided = (r.cobalt_wins + r.ember_wins).max(1e-6);
    vec![
        ("Cobalt's share of decided rounds (%)", 100.0 * r.cobalt_wins / decided, 30.0, 70.0),
        ("rounds finished (%)", 100.0 * finished, 85.0, 100.0),
        ("round length (min)", r.minutes.mean, 6.0, 10.0),
        ("spawn deaths (%)", r.spawn_deaths.mean, 0.0, 3.0),
        ("bots stuck (%)", r.stuck.mean, 0.0, 1.5),
        ("kills per minute", r.kills_per_minute.mean, 8.0, 30.0),
    ]
}

/// A top-down picture of the map (`map.png`): the ground shaded by height, water, blocks, where
/// people died (red) and where bots stood stuck (yellow).
fn write_map(path: &std::path::Path, results: &[MatchResult]) {
    let half = shared::map::arena_half();
    const SCALE: f32 = 2.0;
    let n = (2.0 * half * SCALE) as usize;
    let mut img = vec![[0u8; 3]; n * n];
    let px = |x: f32, z: f32| {
        let (i, j) = (((x + half) * SCALE) as isize, ((z + half) * SCALE) as isize);
        (i >= 0 && j >= 0 && (i as usize) < n && (j as usize) < n).then(|| j as usize * n + i as usize)
    };
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f32 / SCALE - half, j as f32 / SCALE - half);
            let h = shared::terrain::height(x, z);
            let v = (90.0 + h * 6.0).clamp(0.0, 255.0) as u8;
            img[j * n + i] = if shared::terrain::water_level(x, z).is_some() { [40, 80, 170] } else { [v / 2, v, v / 2] };
        }
    }
    for b in shared::movement::level_blocks() {
        let a = b.aabb();
        let mut x = a.min.x;
        while x <= a.max.x {
            let mut z = a.min.z;
            while z <= a.max.z {
                if let Some(k) = px(x, z) {
                    img[k] = [35, 35, 35];
                }
                z += 0.5 / SCALE;
            }
            x += 0.5 / SCALE;
        }
    }
    let dot = |at: Vec3, colour: [u8; 3], img: &mut Vec<[u8; 3]>| {
        for (dx, dz) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
            if let Some(k) = px(at.x + dx, at.z + dz) {
                img[k] = colour;
            }
        }
    };
    // Control points (rings: blue / orange for the bases) and vehicles (white).
    for p in shared::conquest::points() {
        let colour = match p.home {
            Some(Team::Cobalt) => [60, 120, 255],
            Some(Team::Ember) => [255, 140, 30],
            None => [255, 255, 255],
        };
        for k in 0..360 {
            let a = k as f32 / 360.0 * std::f32::consts::TAU;
            for r in [p.radius, p.radius + 0.5] {
                dot(p.pos + Vec3::new(a.cos(), 0.0, a.sin()) * r, colour, &mut img);
            }
        }
    }
    for v in &shared::map::map().vehicles {
        for dx in -2..=2 {
            for dz in -2..=2 {
                dot(Vec3::new(v.x + dx as f32 * 0.5, 0.0, v.z + dz as f32 * 0.5), [250, 250, 250], &mut img);
            }
        }
    }
    for m in results {
        for e in &m.events {
            if let GameEvent::PlayerKilled { at, .. } = &e.event {
                dot(Vec3::from(*at), [230, 40, 40], &mut img);
            }
        }
        for at in stuck_spots(&m.samples).1 {
            dot(at, [255, 230, 0], &mut img);
        }
    }
    let rows: Vec<u8> = img.chunks(n).flat_map(|row| std::iter::once(0u8).chain(row.iter().flat_map(|p| *p))).collect();
    let _ = std::fs::write(path, png(n as u32, n as u32, &rows));
}

/// A minimal PNG encoder (8-bit RGB, rows already prefixed with filter 0, stored uncompressed).
fn png(w: u32, h: u32, rows: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let chunk = |out: &mut Vec<u8>, kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    // zlib: stored blocks of up to 65535 bytes, then the Adler-32 of the data.
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = rows.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push((i + 1 == blocks.len()) as u8);
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut bsum) = (1u32, 0u32);
    for &x in rows {
        a = (a + x as u32) % 65521;
        bsum = (bsum + a) % 65521;
    }
    z.extend_from_slice(&((bsum << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// `1.23 ±0.05`, plus the change from the previous run when there is one (`*` when the change is
/// bigger than both runs' error bars combined, so probably real).
fn show(s: Stat, prev: Option<Stat>, digits: usize) -> String {
    let mut out = format!("{:.*} ±{:.*}", digits, s.mean, digits, s.se);
    if let Some(p) = prev {
        let d = s.mean - p.mean;
        let real = d.abs() > 2.0 * (s.se.powi(2) + p.se.powi(2)).sqrt();
        out += &format!("  ({}{:.*}{})", if d >= 0.0 { "+" } else { "" }, digits, d, if real { " *" } else { "" });
    }
    out
}

fn render(r: &Report, prev: Option<&Report>) -> String {
    let mut s = String::new();
    let mut line = |l: String| {
        s += &l;
        s.push('\n');
    };
    line(format!("== balance: {} matches{}", r.matches, if r.tune.is_empty() { String::new() } else { format!(", tuned: {}", r.tune.join(" ")) }));
    if let Some(p) = prev {
        line(format!(
            "   compared with the previous run ({} matches{}); * = probably a real change",
            p.matches,
            if p.tune.is_empty() { String::new() } else { format!(", tuned: {}", p.tune.join(" ")) }
        ));
    }
    line(format!(
        "wins: Cobalt {:.0}%  Ember {:.0}%  unfinished {:.0}%   match length {} min   kills/min {}",
        r.cobalt_wins * 100.0,
        r.ember_wins * 100.0,
        r.unfinished * 100.0,
        show(r.minutes, prev.map(|p| p.minutes), 1),
        show(r.kills_per_minute, prev.map(|p| p.kills_per_minute), 1)
    ));
    line(format!(
        "captures/match {}   median life {} s   spawn deaths {} %",
        show(r.captures_per_match, prev.map(|p| p.captures_per_match), 1),
        show(r.median_life_secs, prev.map(|p| p.median_life_secs), 1),
        show(r.spawn_deaths, prev.map(|p| p.spawn_deaths), 1),
    ));
    line(format!("bots stuck (still, away from the points) {} %", show(r.stuck, prev.map(|p| p.stuck), 1)));
    line("-- K/D by class".into());
    for (k, v) in &r.class_kd {
        line(format!("  {k:<10} {}", show(*v, prev.and_then(|p| p.class_kd.get(k).copied()), 2)));
    }
    line("-- weapons: share of kills (%), median kill distance (m)".into());
    let mut weapons: Vec<_> = r.weapon_share.iter().collect();
    weapons.sort_by(|a, b| b.1.mean.total_cmp(&a.1.mean));
    for (k, v) in weapons {
        line(format!(
            "  {k:<15} {:<28} {:>5.1} m",
            show(*v, prev.and_then(|p| p.weapon_share.get(k).copied()), 1),
            r.weapon_distance.get(k).copied().unwrap_or(0.0)
        ));
    }
    line("-- other kills per match".into());
    for (k, v) in &r.other_causes {
        line(format!("  {k:<15} {}", show(*v, prev.and_then(|p| p.other_causes.get(k).copied()), 1)));
    }
    let pa = prev.map(|p| p.anti_air);
    line(format!(
        "-- anti-air per match: missiles fired {}   shaken off by flares {}   flares dropped {}",
        show(r.anti_air[0], pa.map(|p| p[0]), 1),
        show(r.anti_air[1], pa.map(|p| p[1]), 1),
        show(r.anti_air[2], pa.map(|p| p[2]), 1)
    ));
    line("-- vehicles per match: boarded, destroyed by the enemy, lost otherwise, kills made".into());
    for (k, v) in &r.vehicles {
        let pv = prev.and_then(|p| p.vehicles.get(k));
        line(format!(
            "  {k:<8} {:<24} {:<24} {:<24} {}",
            show(v[0], pv.map(|p| p[0]), 1),
            show(v[1], pv.map(|p| p[1]), 1),
            show(v[2], pv.map(|p| p[2]), 1),
            show(v[3], pv.map(|p| p[3]), 1)
        ));
    }
    s
}

fn main() {
    let mut args = Args::parse();
    if let Err(e) = shared::map::select(&args.map) {
        eprintln!("--map: {e}");
        std::process::exit(2);
    }
    let out = args.out.clone().unwrap_or_else(|| {
        PathBuf::from(if args.map == shared::map::MAPS[0].0 { "target/balance".to_string() } else { format!("target/balance-{}", args.map) })
    });
    args.out = Some(out.clone());
    if let Err(e) = shared::tuning::set(&args.tune) {
        eprintln!("--tune: {e}");
        std::process::exit(2);
    }
    // Quiet: the simulated servers log every kill and capture.
    std::fs::create_dir_all(&out).expect("can't create the output directory");
    if args.picture {
        write_map(&out.join("map.png"), &[]);
        println!("{}", out.join("map.png").display());
        return;
    }
    let threads = args.threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get() / 2)).max(1);
    eprintln!("Simulating {} matches of up to {} min with {} bots, {threads} at a time...", args.matches, args.minutes, args.bots);
    let started = std::time::Instant::now();
    let next = AtomicU32::new(0);
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= args.matches {
                        break;
                    }
                    let m = run_match(&args, i);
                    eprintln!(
                        "  match {:>2}: {:>4.1} min, {}, tickets {}-{}",
                        i + 1,
                        m.secs / 60.0,
                        m.winner.map_or("unfinished".to_string(), |w| format!("{} won", w.name())),
                        m.tickets[0],
                        m.tickets[1]
                    );
                    results.lock().unwrap().push(m);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|m| m.index);
    let simulated: f32 = results.iter().map(|m| m.secs).sum();
    eprintln!("Simulated {:.0} min in {:.0} s.", simulated / 60.0, started.elapsed().as_secs_f32());

    // Logs for the heatmaps.
    let write_lines = |name: String, lines: Vec<String>| {
        let mut f = std::io::BufWriter::new(std::fs::File::create(out.join(name)).expect("can't write the logs"));
        for l in lines {
            let _ = writeln!(f, "{l}");
        }
    };
    let json = |v: &dyn erased::Json| v.to_json();
    write_lines("events.jsonl".into(), results.iter().flat_map(|m| m.events.iter().map(|e| json(e))).collect());
    write_lines("samples.jsonl".into(), results.iter().flat_map(|m| m.samples.iter().map(|s| json(s))).collect());
    for m in &results {
        write_lines(format!("match-{}.jsonl", m.index + 1), m.events.iter().map(|e| json(e)).collect());
    }

    // The report, compared with the last one.
    let report = report(&args, &results);
    let (path, prev_path) = (out.join("report.json"), out.join("report.prev.json"));
    let prev: Option<Report> = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
    if prev.is_some() {
        let _ = std::fs::rename(&path, &prev_path);
        let _ = std::fs::rename(out.join("report.txt"), out.join("report.prev.txt"));
    }
    let mut text = render(&report, prev.as_ref());
    // Where bots got stuck most (5 m squares), to go and look at.
    let mut counts: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    for m in &results {
        for at in stuck_spots(&m.samples).1 {
            *counts.entry(((at.x / 5.0).round() as i32 * 5, (at.z / 5.0).round() as i32 * 5)).or_default() += 1;
        }
    }
    let mut worst: Vec<_> = counts.into_iter().collect();
    worst.sort_by_key(|w| std::cmp::Reverse(w.1));
    text += "-- where bots stood stuck most (x, z: bot-seconds)\n";
    for ((x, z), n) in worst.iter().take(5) {
        text += &format!("  ({x}, {z}): {n}\n");
    }
    write_map(&out.join("map.png"), &results);
    text += &format!("-- map of deaths (red) and stuck bots (yellow): {}\n", out.join("map.png").display());
    let mut failed = false;
    if args.check {
        text += "-- checks\n";
        for (what, v, lo, hi) in checks(&report) {
            let ok = (lo..=hi).contains(&v);
            failed |= !ok;
            text += &format!("  {} {what}: {v:.1} (want {lo}..{hi})\n", if ok { "ok  " } else { "FAIL" });
        }
    }
    print!("{text}");
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap());
    let _ = std::fs::write(out.join("report.txt"), &text);
    if failed {
        std::process::exit(1);
    }
}

/// Serialising the two record types through one closure.
mod erased {
    pub trait Json {
        fn to_json(&self) -> String;
    }
    impl<T: serde::Serialize> Json for T {
        fn to_json(&self) -> String {
            serde_json::to_string(self).unwrap_or_default()
        }
    }
}

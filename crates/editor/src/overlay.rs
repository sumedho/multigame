//! Overlays tinting the terrain: sightline exposure (computed here, in the background) and
//! heatmaps from bot matches: the last playtest (`scripts/playtest.sh`) or the last balance run
//! (the server's `balance` tool: many simulated matches, so much more data). The editor can run
//! either.

use crate::state::{Built, Editor};
use bevy::prelude::*;
use shared::analysis::{CellMap, exposure_rows, exposure_size};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Overlay>().add_systems(Update, (poll_exposure, poll_playtest));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OverlayMode {
    #[default]
    None,
    /// How much of the surrounding ground can see each spot.
    Exposure,
    /// Where people died in the last playtest.
    Deaths,
    /// Where people spent their time in the last playtest.
    Traffic,
    /// Where the killers stood.
    Kills,
    /// Kills made from each spot minus deaths there: strong positions (positive) and death traps
    /// (negative). Signed, from -1 to 1.
    Advantage,
}

impl OverlayMode {
    /// From bot matches (rather than computed from the map).
    pub fn is_from_matches(self) -> bool {
        matches!(self, OverlayMode::Deaths | OverlayMode::Traffic | OverlayMode::Kills | OverlayMode::Advantage)
    }
}

/// Where the match heatmaps come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Source {
    /// The last `scripts/playtest.sh` (one real-time match over the network).
    #[default]
    Playtest,
    /// The last balance run (`cargo run -p server --bin balance`: many simulated matches).
    Balance,
}

impl Source {
    pub fn dir(self) -> PathBuf {
        match self {
            Source::Playtest => playtest_dir(),
            Source::Balance => repo_root().join("target/balance"),
        }
    }
}

/// Cell size and sight range for the exposure overlay.
pub const EXPOSURE_CELL: f32 = 8.0;
pub const EXPOSURE_RANGE: f32 = 60.0;

#[derive(Resource, Default)]
pub struct Overlay {
    pub mode: OverlayMode,
    pub exposure: Option<CellMap>,
    /// The map revision the exposure was computed for (it's stale after edits).
    pub exposure_revision: u64,
    pub deaths: Option<CellMap>,
    pub traffic: Option<CellMap>,
    pub kills: Option<CellMap>,
    pub advantage: Option<CellMap>,
    /// Where the match heatmaps were (or will be) loaded from.
    pub source: Source,
    /// Bumped when what's shown changes, so the terrain is re-tinted.
    pub revision: u64,
    pub job: Option<ExposureJob>,
    pub playtest: Option<Playtest>,
    /// The last playtest's report.
    pub report: String,
}

impl Overlay {
    pub fn current(&self) -> Option<&CellMap> {
        match self.mode {
            OverlayMode::None => None,
            OverlayMode::Exposure => self.exposure.as_ref(),
            OverlayMode::Deaths => self.deaths.as_ref(),
            OverlayMode::Traffic => self.traffic.as_ref(),
            OverlayMode::Kills => self.kills.as_ref(),
            OverlayMode::Advantage => self.advantage.as_ref(),
        }
    }

    pub fn set_mode(&mut self, mode: OverlayMode) {
        if self.mode != mode {
            self.mode = mode;
            self.revision += 1;
        }
    }

    /// Start computing exposure for the map as it is now.
    pub fn compute_exposure(&mut self, built: &Built, half_size: f32) {
        let n = exposure_size(half_size, EXPOSURE_CELL);
        let job = ExposureJob {
            done: Arc::new(AtomicUsize::new(0)),
            total: n,
            result: Arc::new(Mutex::new(None)),
            revision: built.revision,
        };
        let (grid, blocks) = (built.grid.clone(), built.blocks.clone());
        let (done, result) = (job.done.clone(), job.result.clone());
        std::thread::spawn(move || {
            // A row at a time, so the UI can show progress.
            let mut values = Vec::with_capacity(n * n);
            for row in 0..n {
                values.extend(exposure_rows(&grid, &blocks, half_size, EXPOSURE_CELL, EXPOSURE_RANGE, row..row + 1));
                done.store(row + 1, Ordering::Relaxed);
            }
            *result.lock().unwrap() = Some(CellMap { origin: -half_size, cell: EXPOSURE_CELL, n, values });
        });
        self.job = Some(job);
    }

    /// Load the match heatmaps (deaths, kills, advantage, traffic) from `source`'s logs.
    pub fn load_matches(&mut self, source: Source, half_size: f32) -> Result<(), String> {
        let dir = source.dir();
        let what = match source {
            Source::Playtest => "playtest",
            Source::Balance => "balance run",
        };
        let events = std::fs::read_to_string(dir.join("events.jsonl")).map_err(|e| format!("no {what} events: {e}"))?;
        let samples = std::fs::read_to_string(dir.join("samples.jsonl")).unwrap_or_default();
        let xz = |p: &serde_json::Value| p.as_array().map(|a| (a[0].as_f64().unwrap_or(0.0) as f32, a[2].as_f64().unwrap_or(0.0) as f32));
        let mut deaths = Heat::new(half_size, 8.0);
        let mut kills = Heat::new(half_size, 8.0);
        let mut advantage = Heat::new(half_size, 8.0);
        for line in events.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            if v["type"] != "player_killed" || v["killer"] == v["victim"] {
                continue;
            }
            if let Some((x, z)) = xz(&v["at"]) {
                deaths.add(x, z);
                advantage.add_value(x, z, -1.0);
            }
            if let Some((x, z)) = xz(&v["from"]) {
                kills.add(x, z);
                advantage.add_value(x, z, 1.0);
            }
        }
        let mut traffic = Heat::new(half_size, 8.0);
        for line in samples.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            for p in v["players"].as_array().into_iter().flatten() {
                if p["alive"] == true
                    && let Some(pos) = p["pos"].as_array()
                {
                    traffic.add(pos[0].as_f64().unwrap_or(0.0) as f32, pos[2].as_f64().unwrap_or(0.0) as f32);
                }
            }
        }
        self.deaths = Some(deaths.finish());
        self.kills = Some(kills.finish());
        self.advantage = Some(advantage.finish_signed());
        self.traffic = Some(traffic.finish());
        self.source = source;
        self.report = std::fs::read_to_string(dir.join("report.txt")).unwrap_or_default();
        self.revision += 1;
        Ok(())
    }
}

pub struct ExposureJob {
    pub done: Arc<AtomicUsize>,
    pub total: usize,
    result: Arc<Mutex<Option<CellMap>>>,
    revision: u64,
}

fn poll_exposure(mut overlay: ResMut<Overlay>) {
    let finished = overlay.job.as_ref().and_then(|j| j.result.lock().unwrap().take().map(|m| (m, j.revision)));
    if let Some((map, revision)) = finished {
        overlay.exposure = Some(map);
        overlay.exposure_revision = revision;
        overlay.job = None;
        overlay.mode = OverlayMode::Exposure;
        overlay.revision += 1;
    }
}

/// Counts per cell, normalised so the busiest cell is 1.
struct Heat {
    map: CellMap,
}

impl Heat {
    fn new(half_size: f32, cell: f32) -> Self {
        let n = exposure_size(half_size, cell);
        Self { map: CellMap { origin: -half_size, cell, n, values: vec![0.0; n * n] } }
    }

    fn add(&mut self, x: f32, z: f32) {
        self.add_value(x, z, 1.0);
    }

    fn add_value(&mut self, x: f32, z: f32, value: f32) {
        let m = &mut self.map;
        let ix = ((x - m.origin) / m.cell) as isize;
        let iz = ((z - m.origin) / m.cell) as isize;
        if ix >= 0 && iz >= 0 && (ix as usize) < m.n && (iz as usize) < m.n {
            m.values[ix as usize * m.n + iz as usize] += value;
        }
    }

    /// For signed maps (advantage): smoothed over neighbouring cells (kills and deaths a few
    /// metres apart are the same fight), then scaled to -1..1. The scale ignores the most extreme
    /// few cells, so one hot spot doesn't wash the rest out.
    fn finish_signed(self) -> CellMap {
        let m = self.map;
        let n = m.n;
        let mut smooth = vec![0.0; n * n];
        for ix in 0..n {
            for iz in 0..n {
                let mut sum = 0.0;
                for dx in -1..=1isize {
                    for dz in -1..=1isize {
                        let (x, z) = (ix as isize + dx, iz as isize + dz);
                        if x >= 0 && z >= 0 && (x as usize) < n && (z as usize) < n {
                            let w = if dx == 0 && dz == 0 { 1.0 } else { 0.5 };
                            sum += m.values[x as usize * n + z as usize] * w;
                        }
                    }
                }
                smooth[ix * n + iz] = sum;
            }
        }
        let mut mags: Vec<f32> = smooth.iter().map(|v| v.abs()).filter(|v| *v > 0.0).collect();
        mags.sort_by(f32::total_cmp);
        let scale = mags.get(mags.len().saturating_sub(1) * 97 / 100).copied().unwrap_or(1.0).max(1.0);
        CellMap { values: smooth.iter().map(|v| (v / scale).clamp(-1.0, 1.0)).collect(), ..m }
    }

    fn finish(mut self) -> CellMap {
        let max = self.map.values.iter().copied().fold(0.0, f32::max).max(1.0);
        for v in &mut self.map.values {
            *v /= max;
        }
        self.map
    }
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn playtest_dir() -> PathBuf {
    repo_root().join("target/playtest")
}

/// Bot matches running in the background: a playtest or a balance run.
pub struct Playtest {
    child: Child,
    pub started: std::time::Instant,
    /// Roughly how long it should take, for the progress bar.
    pub secs: u32,
    pub source: Source,
}

impl Playtest {
    /// Runs `scripts/playtest.sh` on the saved map (the game embeds the map file when it builds).
    pub fn start(secs: u32, bots: u32) -> Result<Self, String> {
        Self::run(format!("scripts/playtest.sh {secs} {bots} > target/playtest-report.txt 2>&1"), secs + 60, Source::Playtest)
    }

    /// Runs the balance tool (simulated matches, much faster than real time) on the saved map.
    pub fn balance(matches: u32) -> Result<Self, String> {
        Self::run(
            format!("cargo run -q -p server --bin balance -- --matches {matches} > target/balance-run.txt 2>&1"),
            60 + matches * 5,
            Source::Balance,
        )
    }

    fn run(command: String, secs: u32, source: Source) -> Result<Self, String> {
        let log = std::fs::File::create(std::env::temp_dir().join("multigame-editor-playtest.log")).map_err(|e| e.to_string())?;
        let child = Command::new("zsh")
            .arg("-c")
            .arg(command)
            .current_dir(repo_root())
            .stdout(Stdio::from(log.try_clone().map_err(|e| e.to_string())?))
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(|e| format!("couldn't start it: {e}"))?;
        Ok(Self { child, started: std::time::Instant::now(), secs, source })
    }
}

fn poll_playtest(mut overlay: ResMut<Overlay>, mut editor: ResMut<Editor>) {
    let Some(playtest) = overlay.playtest.as_mut() else {
        return;
    };
    let source = playtest.source;
    match playtest.child.try_wait() {
        Ok(Some(status)) => {
            overlay.playtest = None;
            if source == Source::Playtest {
                let report = std::fs::read_to_string(repo_root().join("target/playtest-report.txt")).unwrap_or_default();
                // Keep the report with the logs, and show the summary part.
                let summary = report.lines().skip_while(|l| !l.starts_with("==")).collect::<Vec<_>>().join("\n");
                let _ = std::fs::write(playtest_dir().join("report.txt"), &summary);
            }
            let half = editor.map.half_size;
            editor.status = match overlay.load_matches(source, half) {
                Ok(()) if status.success() => "Finished: match overlays loaded".into(),
                Ok(()) => format!("Exited with {status}"),
                Err(e) => format!("Finished, but: {e}"),
            };
            overlay.mode = OverlayMode::Advantage;
            overlay.revision += 1;
        }
        Ok(None) => {}
        Err(e) => {
            editor.status = format!("Bot matches: {e}");
            overlay.playtest = None;
        }
    }
}

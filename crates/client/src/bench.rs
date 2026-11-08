//! `--bench <secs>`: a rendering benchmark. The camera flies a fixed loop round the middle of the
//! map (over the river, the objectives and whatever the bots are doing), rendering offscreen with
//! no frame cap, while every frame's time is recorded. At the end it prints a summary and writes
//! it as JSON (`--bench-out`, default `target/bench/latest.json`), then exits. `scripts/bench.sh`
//! runs it against a server full of bots and compares with the previous run.
//!
//! Frame time here is the whole frame (game logic, rendering on the CPU and waiting for the GPU),
//! which is what decides the frame rate you get.

use crate::player::FpsCamera;
use bevy::prelude::*;
use serde::Serialize;

/// Seconds at the start that aren't measured (shaders compiling, assets loading, connecting).
const WARMUP_SECS: f32 = 4.0;

pub struct BenchPlugin {
    pub secs: f32,
}

impl Plugin for BenchPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Bench { secs: self.secs, frames: Vec::new(), started: None })
            .add_systems(Update, record)
            .add_systems(PostUpdate, fly_camera.before(TransformSystems::Propagate).after(crate::player::CameraPlacement));
    }
}

#[derive(Resource)]
struct Bench {
    secs: f32,
    /// Frame times (seconds) since the warm-up ended.
    frames: Vec<f32>,
    /// When measuring started (real seconds).
    started: Option<f32>,
}

#[derive(Serialize)]
struct Report {
    frames: usize,
    secs: f32,
    fps_avg: f32,
    frame_ms_avg: f32,
    frame_ms_p50: f32,
    frame_ms_p95: f32,
    frame_ms_p99: f32,
    frame_ms_max: f32,
    entities: u32,
    meshes: usize,
    adapter: String,
    resolution: [u32; 2],
}

/// A loop round the middle of the map at 150 m out and 45 m up, looking in at the centre, once
/// per run (so every run sees the same views).
fn fly_camera(time: Res<Time<Real>>, bench: Res<Bench>, mut camera: Query<&mut Transform, With<FpsCamera>>) {
    let Ok(mut tf) = camera.single_mut() else {
        return;
    };
    let t = bench.started.map_or(0.0, |s| (time.elapsed_secs() - s) / bench.secs);
    let angle = t * core::f32::consts::TAU;
    let centre = Vec3::new(0.0, shared::terrain::height(0.0, 0.0), 0.0);
    let eye = centre + Vec3::new(angle.cos() * 150.0, 45.0, angle.sin() * 150.0);
    *tf = Transform::from_translation(eye).looking_at(centre + Vec3::Y * 5.0, Vec3::Y);
}

fn record(
    time: Res<Time<Real>>,
    mut bench: ResMut<Bench>,
    entities: Query<Entity>,
    meshes: Res<Assets<Mesh>>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    args: Res<crate::Args>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    let Some(started) = bench.started else {
        if now >= WARMUP_SECS {
            bench.started = Some(now);
        }
        return;
    };
    bench.frames.push(time.delta_secs());
    if now - started < bench.secs {
        return;
    }
    let mut ms: Vec<f32> = bench.frames.iter().map(|f| f * 1000.0).collect();
    ms.sort_by(f32::total_cmp);
    let pct = |p: f32| ms[((ms.len() - 1) as f32 * p).round() as usize];
    let total: f32 = ms.iter().sum();
    let report = Report {
        frames: ms.len(),
        secs: total / 1000.0,
        fps_avg: ms.len() as f32 / (total / 1000.0),
        frame_ms_avg: total / ms.len() as f32,
        frame_ms_p50: pct(0.5),
        frame_ms_p95: pct(0.95),
        frame_ms_p99: pct(0.99),
        frame_ms_max: *ms.last().unwrap(),
        entities: entities.iter().count() as u32,
        meshes: meshes.len(),
        adapter: adapter.map_or("unknown".into(), |a| a.name.clone()),
        resolution: [1280, 720],
    };
    let json = serde_json::to_string_pretty(&report).unwrap();
    println!("BENCH {}", serde_json::to_string(&report).unwrap());
    let out = args.bench_out.clone().unwrap_or_else(|| "target/bench/latest.json".into());
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&out, json) {
        error!("Couldn't write {}: {e}", out.display());
    }
    exit.write(AppExit::Success);
}

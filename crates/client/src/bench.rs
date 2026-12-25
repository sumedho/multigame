//! `--bench <secs>`: a rendering benchmark. The camera flies a fixed loop round the middle of the
//! map (over the river, the objectives and whatever the bots are doing), rendering offscreen with
//! no frame cap, while every frame's time is recorded. With a `--script`, it measures the player's
//! own first-person view instead (e.g. `--script launcher --class engineer`). At the end it prints a summary and writes
//! it as JSON (`--bench-out`, default `target/bench/latest.json`), then exits. `scripts/bench.sh`
//! runs it against a server full of bots and compares with the previous run.
//!
//! Frame time here is the whole frame (game logic, rendering on the CPU and waiting for the GPU),
//! which is what decides the frame rate you get.
//!
//! It also watches the renderer's pipeline cache: a GPU pipeline that's first needed after the
//! warm-up (some effect or model nobody had seen yet) is reported as a "late pipeline", with when
//! it was ready. On macOS and in the browser pipelines are compiled synchronously, so a late one
//! can stall that frame (badly, if the driver's shader cache is cold).

use crate::player::FpsCamera;
use bevy::prelude::*;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
use bevy::render::{Render, RenderApp};
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// Pipelines that became ready, as the render world sees them (drained by the main world).
#[derive(Resource, Clone, Default)]
struct PipelineLog(Arc<Mutex<Vec<String>>>);

/// Seconds at the start that aren't measured (shaders compiling, assets loading, connecting).
const WARMUP_SECS: f32 = 4.0;

pub struct BenchPlugin {
    pub secs: f32,
}

impl Plugin for BenchPlugin {
    fn build(&self, app: &mut App) {
        let log = PipelineLog::default();
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.insert_resource(log.clone()).add_systems(Render, watch_pipelines);
        }
        app.insert_resource(log)
            .insert_resource(Bench { secs: self.secs, frames: Vec::new(), spikes: Vec::new(), late: Vec::new(), warm_pipelines: 0, started: None })
            .add_systems(Update, record)
            .add_systems(PostUpdate, fly_camera.before(TransformSystems::Propagate).after(crate::player::CameraPlacement));
    }
}

#[derive(Resource)]
struct Bench {
    secs: f32,
    /// Frame times (seconds) since the warm-up ended.
    frames: Vec<f32>,
    /// Slow frames: (seconds since the client started, milliseconds).
    spikes: Vec<(f32, f32)>,
    /// Pipelines first ready after the warm-up: (seconds since start, what).
    late: Vec<(f32, String)>,
    /// Pipelines compiled during the warm-up.
    warm_pipelines: usize,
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
    /// Frames over `SPIKE_MS`: [seconds since start, ms], worst first (at most 10).
    spikes: Vec<[f32; 2]>,
    /// GPU pipelines first needed after the warm-up (seconds since start, which).
    late_pipelines: Vec<(f32, String)>,
    /// How many were compiled during the warm-up.
    warmup_pipelines: usize,
}

/// Note each pipeline as it becomes ready.
fn watch_pipelines(cache: Res<PipelineCache>, log: Res<PipelineLog>, mut ready: Local<Vec<bool>>) {
    for (i, p) in cache.pipelines().enumerate() {
        if ready.len() <= i {
            ready.resize(i + 1, false);
        }
        if !ready[i] && matches!(p.state, CachedPipelineState::Ok(_)) {
            ready[i] = true;
            let what = match &p.descriptor {
                bevy::material::descriptor::PipelineDescriptor::RenderPipelineDescriptor(d) => {
                    format!("{} ({:?})", d.label.as_deref().unwrap_or("render"), d.vertex.shader.path())
                }
                bevy::material::descriptor::PipelineDescriptor::MeshPipelineDescriptor(d) => {
                    format!("{} (mesh)", d.label.as_deref().unwrap_or("mesh"))
                }
                bevy::material::descriptor::PipelineDescriptor::ComputePipelineDescriptor(d) => {
                    format!("{} (compute)", d.label.as_deref().unwrap_or("compute"))
                }
            };
            log.0.lock().unwrap().push(what);
        }
    }
}

/// A frame slower than this is a hitch worth knowing about (3 frames at 60 fps).
const SPIKE_MS: f32 = 50.0;

/// A loop round the middle of the map at 150 m out and 45 m up, looking in at the centre, once
/// per run (so every run sees the same views).
fn fly_camera(
    time: Res<Time<Real>>,
    bench: Res<Bench>,
    args: Res<crate::Args>,
    mut camera: Query<&mut Transform, With<FpsCamera>>,
) {
    let Ok(mut tf) = camera.single_mut() else {
        return;
    };
    if args.script.is_some() {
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
    log: Res<PipelineLog>,
    args: Res<crate::Args>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    let fresh: Vec<String> = log.0.lock().unwrap().drain(..).collect();
    if bench.started.is_some() {
        for what in fresh {
            warn!("BENCH LATE PIPELINE at {now:.2}s: {what}");
            bench.late.push((now, what));
        }
    } else {
        bench.warm_pipelines += fresh.len();
    }
    let Some(started) = bench.started else {
        if now >= WARMUP_SECS {
            bench.started = Some(now);
        }
        return;
    };
    let dt = time.delta_secs();
    bench.frames.push(dt);
    if dt * 1000.0 > SPIKE_MS {
        // Logged as it happens, so it can be lined up with the rest of the log.
        warn!("BENCH SPIKE {:.1} ms at {now:.2}s", dt * 1000.0);
        bench.spikes.push((now, dt * 1000.0));
    }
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
        resolution: crate::offscreen_size(),
        spikes: {
            let mut s = bench.spikes.clone();
            s.sort_by(|a, b| b.1.total_cmp(&a.1));
            s.into_iter().take(10).map(|(t, ms)| [t, ms]).collect()
        },
        late_pipelines: bench.late.clone(),
        warmup_pipelines: bench.warm_pipelines,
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


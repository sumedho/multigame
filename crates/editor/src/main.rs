//! Map editor: `cargo run -p editor [-- path/to/map.json]` (defaults to the game's map).
//!
//! egui panels around a 3D view rendered by Bevy (wgpu). The map is built with exactly the same
//! code as the game (terrain, blocks, points), so what you see is what you play. Edit, save, then
//! playtest with bots straight from the editor and look at the death / traffic heatmaps, or check
//! sightlines with the exposure overlay. See `crates/editor/README.md`.

// Bevy systems routinely take many parameters.
#![allow(clippy::too_many_arguments)]

mod camera;
mod overlay;
mod pick;
mod scene;
mod state;
mod ui;

use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::EguiPlugin;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(about = "Multigame map editor")]
struct Args {
    /// Map file to edit (default: the game's map, crates/shared/maps/highlands.json).
    map: Option<PathBuf>,
    /// Save a screenshot of the window here after a few seconds, then exit (for checking the UI).
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Start with an overlay showing: exposure, deaths, kills, advantage or traffic.
    #[arg(long)]
    overlay: Option<String>,
    /// Load the match overlays from the last balance run (target/balance) instead of the last
    /// playtest.
    #[arg(long)]
    balance: bool,
    /// Start looking straight down.
    #[arg(long)]
    top: bool,
}

/// Present when the editor is running unattended (screenshots): input is ignored.
#[derive(Resource)]
pub struct NoInput;

fn main() {
    let args = Args::parse();
    let path = args.map.unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../shared/maps/highlands.json"));
    let editor = match state::Editor::open(path) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Couldn't open the map: {e}");
            std::process::exit(1);
        }
    };
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "Multigame map editor".into(),
            resolution: WindowResolution::new(1600, 950),
            // A screenshot run shouldn't grab focus from whatever you're doing.
            focused: args.screenshot.is_none(),
            ..default()
        }),
        ..default()
    }))
    .add_plugins(EguiPlugin::default())
    .insert_resource(editor)
    .add_plugins((scene::ScenePlugin, overlay::OverlayPlugin, camera::CameraPlugin, pick::PickPlugin, ui::UiPlugin));
    let overlay = args.overlay.clone();
    let top = args.top;
    let balance = args.balance;
    app.add_systems(PostStartup, move |mut o: ResMut<overlay::Overlay>, built: Res<state::Built>, editor: Res<state::Editor>, mut cam: Single<&mut camera::Orbit>| {
        match overlay.as_deref() {
            Some("exposure") => o.compute_exposure(&built, editor.map.half_size),
            Some(mode @ ("deaths" | "traffic" | "kills" | "advantage")) => {
                let source = if balance { overlay::Source::Balance } else { overlay::Source::Playtest };
                let _ = o.load_matches(source, editor.map.half_size);
                o.set_mode(match mode {
                    "deaths" => overlay::OverlayMode::Deaths,
                    "kills" => overlay::OverlayMode::Kills,
                    "advantage" => overlay::OverlayMode::Advantage,
                    _ => overlay::OverlayMode::Traffic,
                });
            }
            _ => {}
        }
        if top {
            cam.pitch = 1.55;
            cam.yaw = 0.0;
        }
    });
    if args.screenshot.is_some() {
        // Ignore the mouse and keyboard: the window may be under your cursor.
        app.insert_resource(NoInput);
    }
    if let Some(out) = args.screenshot {
        app.add_systems(Update, move |time: Res<Time>, mut done: Local<u8>, mut commands: Commands, mut exit: MessageWriter<AppExit>| {
            use bevy::render::view::screenshot::{Screenshot, save_to_disk};
            let t = time.elapsed_secs();
            if *done == 0 && t > 4.0 {
                *done = 1;
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(out.clone()));
            }
            if t > 5.5 {
                exit.write(AppExit::Success);
            }
        });
    }
    app.run();
}

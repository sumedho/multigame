//! Game client. The same code builds natively (Metal/Vulkan/DX12) and for the browser (WebGPU).
//!
//! Native: `cargo run -p client -- [server_addr] [flags]` (see `--help`; defaults to
//! 127.0.0.1:5888). Useful flags for development:
//! - `--headless`: no window or rendering, just the network, input and prediction. For scripted
//!   test clients; run as many as you like.
//! - `--script <driver|gunner|attacker|autofire>` (debug builds): play a scripted test.
//! - `--screenshot out.png [--screenshot-after 5]`: save a screenshot after N seconds, then exit.
//! - `--exit-after <secs>`.
//! - `--look yaw,pitch` (degrees): hold the camera on that view (for staged screenshots).
//! - `--bench <secs> [--bench-out file.json]`: a rendering benchmark (see `bench.rs`,
//!   `scripts/bench.sh`).
//! - `--map <id>`: the map to load (the server's wins: on another, the client restarts on it).
//! - `--play` skips the start menu (so do `--headless`, `--script` and `--screenshot`; `--menu`
//!   forces it); `--name` sets your name.
//!
//! Browser: a packaged server (`scripts/package.sh`) serves the client itself: open the address it
//! prints (it adds the game `port=`, certificate `digest=` and `map=` to the URL's `#`). In
//! development, `trunk serve` from `crates/client`, then the URL the server prints
//! (`http://localhost:8090/#digest=ABCD...`). Add `&server=1.2.3.4:5888` (or a name and port) to
//! the hash to connect to a server that isn't the page's host.
// Bevy systems routinely have "complex" query types and many parameters.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

#[cfg(not(target_family = "wasm"))]
mod bench;
mod combat;
mod details;
mod dressing;
mod conquest;
mod hud;
mod net;
mod menu;
mod models;
mod player;
mod settings;
mod soldier;
mod sound;
#[cfg(all(debug_assertions, not(target_family = "wasm")))]
mod testing;
mod vehicles;
mod supplies;
mod warmup;
mod block;
mod chunks;
mod sky;
mod story;
mod clouds;
mod wreck;
mod volcano;
mod tether;
mod storm;
mod fleet;
mod hulks;
mod plants;
mod wildlife;
mod water;
mod world;
mod ground;
mod model_material;
mod effects;
mod explosions;
mod look;
mod mapsync;

use bevy::prelude::*;
use bevy::window::{PresentMode, WindowResolution};
use lightyear::prelude::client::ClientPlugins;
use shared::protocol::Look;
use std::net::SocketAddr;

/// Command-line options (native only; the browser build always uses the defaults).
#[derive(Debug, Clone, Resource)]
#[cfg_attr(not(target_family = "wasm"), derive(clap::Parser))]
#[cfg_attr(not(target_family = "wasm"), command(about = "Multigame client"))]
pub struct Args {
    /// Server address.
    pub server: Option<SocketAddr>,
    /// The name `server` was given by, when it was (set by the start menu; in the browser the
    /// connection goes to the name).
    #[cfg_attr(not(target_family = "wasm"), arg(skip))]
    pub server_host: Option<String>,
    /// Run without a window or rendering (for scripted test clients).
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub headless: bool,
    /// Scripted test to play (debug builds): driver, gunner, attacker, tank, pilot, autofire, or
    /// menu (fills in the start menu and deploys).
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub script: Option<String>,
    /// Save a screenshot here (PNG), then exit.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub screenshot: Option<std::path::PathBuf>,
    /// Seconds to wait before taking the screenshot.
    #[cfg_attr(not(target_family = "wasm"), arg(long, default_value_t = 5.0))]
    pub screenshot_after: f32,
    /// Exit after this many seconds.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub exit_after: Option<f32>,
    /// Ask to join this team ("cobalt" or "ember") instead of being auto-balanced.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub team: Option<String>,
    /// Class to (re)spawn as: assault, engineer, medic or recon.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub class: Option<String>,
    /// Your name.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub name: Option<String>,
    /// Skip the start menu and join straight away.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub play: bool,
    /// Show the start menu even with --screenshot or --script.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub menu: bool,
    /// Hold the camera on this view, "yaw,pitch" in degrees (0,0 looks along -Z), e.g. for a
    /// staged screenshot.
    #[cfg_attr(not(target_family = "wasm"), arg(long, allow_hyphen_values = true))]
    pub look: Option<String>,
    /// Run a rendering benchmark for this many seconds (after a warm-up), then exit.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub bench: Option<f32>,
    /// Where to write the benchmark's results (JSON).
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub bench_out: Option<std::path::PathBuf>,
    /// Graphics quality for this run: low, medium or high (otherwise the saved setting).
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub graphics: Option<String>,
    /// The map to load (highlands, atoll, narrows). The server's map wins: on a different one the
    /// client restarts itself on the server's (`mapsync.rs`). In the browser, `#map=` in the URL.
    #[cfg_attr(not(target_family = "wasm"), arg(long))]
    pub map: Option<String>,
}

impl Args {
    /// Whether to go straight into the game rather than showing the start menu.
    fn skip_menu(&self) -> bool {
        let menu_script = self.script.as_deref() == Some("menu");
        !self.menu
            && !menu_script
            && (self.play || self.headless || self.script.is_some() || self.screenshot.is_some() || self.bench.is_some())
    }
}

/// The start menu, then the game. There's no way back to the menu (yet): you're connected for the
/// rest of the session.
#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameState {
    #[default]
    Menu,
    Playing,
}

fn parse_args() -> Args {
    #[cfg(not(target_family = "wasm"))]
    {
        <Args as clap::Parser>::parse()
    }
    #[cfg(target_family = "wasm")]
    {
        Args {
            server: None,
            server_host: None,
            headless: false,
            script: None,
            screenshot: None,
            screenshot_after: 5.0,
            exit_after: None,
            team: None,
            class: None,
            name: None,
            play: false,
            menu: false,
            look: None,
            bench: None,
            bench_out: None,
            graphics: None,
            map: net::url_param("map"),
        }
    }
}

fn main() {
    #[cfg(target_family = "wasm")]
    console_error_panic_hook::set_once();
    let mut args = parse_args();
    // The map, before anything builds the terrain or the level from it.
    if let Some(map) = &args.map
        && let Err(e) = shared::map::select(map)
    {
        // (Logging hasn't started yet.)
        eprintln!("--map: {e}");
    }
    // Test clients use their own settings, not the player's.
    let mut settings = if args.headless || args.script.is_some() { settings::Settings::default() } else { settings::Settings::load() };
    if let Some(graphics) = &args.graphics {
        settings.graphics = graphics.clone();
    }
    // (So the start menu shows what was asked for.)
    if let Some(class) = &args.class {
        settings.class = class.clone();
    }
    if let Some(team) = &args.team {
        settings.team = team.clone();
    }
    if args.skip_menu() && args.name.is_none() && !settings.name.is_empty() {
        args.name = Some(settings.name.clone());
    }

    let mut app = App::new();
    app.insert_resource(settings);
    // First, so plugins can read it while building.
    app.insert_resource(args.clone());
    if args.headless {
        #[cfg(not(target_family = "wasm"))]
        if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
            // SAFETY: single-threaded at this point, before Bevy starts any threads.
            unsafe { std::env::set_var("NO_COLOR", "1") };
        }
        app.add_plugins((
            MinimalPlugins.set(bevy::app::ScheduleRunnerPlugin::run_loop(std::time::Duration::from_secs_f64(
                1.0 / 60.0,
            ))),
            bevy::log::LogPlugin::default(),
            bevy::state::app::StatesPlugin,
            TransformPlugin,
            bevy::input::InputPlugin,
        ));
    } else {
        add_window_plugins(&mut app, args.screenshot.is_some() || args.bench.is_some(), args.bench.is_some());
    }
    app.insert_state(if args.skip_menu() { GameState::Playing } else { GameState::Menu });
    app.add_plugins(ClientPlugins { tick_duration: shared::TICK_DURATION });
    app.add_plugins(shared::SharedPlugin);
    // Simulation: connection, input, prediction, vehicle timelines.
    app.add_plugins((net::NetPlugin, player::PlayerPlugin, vehicles::VehiclesPlugin, conquest::ConquestPlugin, mapsync::MapSyncPlugin));
    if args.headless {
        // Nobody reads the cosmetic messages without a renderer, so drop them.
        app.add_systems(Last, combat::drain_cosmetic_messages);
    } else {
        // Presentation: everything you see.
        app.add_plugins((
            (models::ModelsPlugin, story::StoryPlugin),
            soldier::SoldierPlugin,
            world::WorldPlugin,
            (water::WaterPlugin, sky::SkyPlugin, clouds::CloudsPlugin, wreck::WreckPlugin, fleet::FleetPlugin, volcano::VolcanoPlugin, tether::TetherPlugin, storm::StormPlugin),
            (hulks::HulksPlugin, wildlife::WildlifePlugin, block::BlockMaterialPlugin, ground::GroundPlugin, model_material::ModelMaterialPlugin),
            (effects::EffectsPlugin, explosions::ExplosionsPlugin),
            warmup::WarmupPlugin,
            player::PlayerViewPlugin,
            combat::CombatPlugin,
            hud::HudPlugin,
            vehicles::VehicleViewPlugin,
            conquest::ConquestViewPlugin,
            supplies::SuppliesViewPlugin,
            sound::SoundPlugin,
            menu::MenuPlugin,
        ));
    }
    #[cfg(all(debug_assertions, not(target_family = "wasm")))]
    app.add_plugins(testing::TestingPlugin);

    if let Some(secs) = args.exit_after {
        app.add_systems(Update, move |time: Res<Time<Real>>, mut exit: MessageWriter<AppExit>| {
            if time.elapsed_secs() >= secs {
                exit.write(AppExit::Success);
            }
        });
    }
    if (args.screenshot.is_some() || args.bench.is_some()) && !args.headless {
        app.add_systems(PreStartup, setup_offscreen).add_observer(render_offscreen);
    }
    if args.screenshot.is_some() && !args.headless {
        app.add_systems(Update, take_screenshot);
    }
    #[cfg(not(target_family = "wasm"))]
    if let Some(secs) = args.bench.filter(|_| !args.headless) {
        app.add_plugins(bench::BenchPlugin { secs });
    }
    if let Some((yaw, pitch)) = args.look.as_deref().and_then(|l| l.split_once(',')) {
        let look = Look {
            yaw: yaw.trim().parse::<f32>().unwrap_or(0.0).to_radians(),
            pitch: pitch.trim().parse::<f32>().unwrap_or(0.0).to_radians(),
        };
        app.add_systems(PreUpdate, move |mut local: ResMut<player::LocalLook>| local.0 = look);
    }
    app.run();
}

/// `offscreen`: screenshot and benchmark runs render into an image, with the window hidden.
/// `uncapped`: no vsync (benchmarks).
fn add_window_plugins(app: &mut App, offscreen: bool, uncapped: bool) {
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Multigame".into(),
                    resolution: WindowResolution::new(1280, 720),
                    present_mode: if uncapped { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync },
                    // Browser: fill the page, and let the game have keys like Tab and Space.
                    fit_canvas_to_parent: true,
                    prevent_default_event_handling: true,
                    // Screenshot mode renders offscreen (see `take_screenshot`), so keep the
                    // window out of the way.
                    visible: !offscreen,
                    ..default()
                }),
                ..default()
            })
            .set(AssetPlugin {
                // Don't request `.meta` files that don't exist (avoids 404 spam on the web).
                meta_check: bevy::asset::AssetMetaCheck::Never,
                ..default()
            }),
    );
    // Keep running at full rate when the window isn't focused. Bevy normally throttles unfocused
    // windows, which would starve the network connection (late inputs, timeouts) when you alt-tab.
    app.insert_resource(bevy::winit::WinitSettings::continuous());
}

/// The size of the offscreen image: 1280x720, or `MULTIGAME_RES=2560x1440` (to benchmark or
/// screenshot at a player's real resolution: the shaders' cost goes with the pixel count).
pub fn offscreen_size() -> [u32; 2] {
    std::env::var("MULTIGAME_RES")
        .ok()
        .and_then(|r| r.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])))
        .unwrap_or([1280, 720])
}

/// Where the camera renders in screenshot mode.
#[derive(Resource)]
struct Offscreen(Handle<Image>);

/// Screenshot mode renders the camera (and the HUD) into an image rather than the window. A
/// window that the OS considers occluded (covered by another app, on another desktop, the display
/// asleep) isn't rendered at all, so capturing the window would often give a black image.
fn setup_offscreen(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    use bevy::render::render_resource::TextureFormat;
    let [w, h] = offscreen_size();
    let image = Image::new_target_texture(w, h, TextureFormat::Rgba8UnormSrgb, None);
    commands.insert_resource(Offscreen(images.add(image)));
}

fn render_offscreen(add: On<Add<Camera3d>>, offscreen: Res<Offscreen>, mut commands: Commands) {
    commands.entity(add.entity).insert((
        bevy::camera::RenderTarget::Image(offscreen.0.clone().into()),
        bevy::ui::IsDefaultUiCamera,
    ));
}

/// `--screenshot`: after the delay, capture the window to the file and exit.
fn take_screenshot(
    time: Res<Time<Real>>,
    args: Res<Args>,
    offscreen: Res<Offscreen>,
    mut taken: Local<bool>,
    mut commands: Commands,
) {
    use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
    if *taken || time.elapsed_secs() < args.screenshot_after {
        return;
    }
    *taken = true;
    let path = args.screenshot.clone().unwrap();
    info!("Taking screenshot: {}", path.display());
    commands
        .spawn(Screenshot::image(offscreen.0.clone()))
        .observe(save_to_disk(path.clone()))
        .observe(move |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
            println!("SCREENSHOT {}", path.display());
            exit.write(AppExit::Success);
        });
}

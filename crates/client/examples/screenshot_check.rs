//! Minimal screenshot check: a red window, captured to target/dev/clear.png after 2 seconds.
//! If that image isn't solid red, window capture doesn't work in this environment, and
//! `client --screenshot` won't either.
//! Run: `cargo run -p client --example screenshot_check`
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .insert_resource(ClearColor(Color::srgb(1.0, 0.0, 0.0)))
        .add_systems(Startup, |mut c: Commands| { c.spawn(Camera3d::default()); })
        .add_systems(Update, |t: Res<Time>, mut done: Local<u8>, mut c: Commands, mut exit: MessageWriter<AppExit>| {
            if t.elapsed_secs() > 2.0 && *done == 0 { *done = 1; c.spawn(Screenshot::primary_window()).observe(save_to_disk("target/dev/clear.png")); }
            if t.elapsed_secs() > 3.0 { exit.write(AppExit::Success); }
        })
        .run();
}

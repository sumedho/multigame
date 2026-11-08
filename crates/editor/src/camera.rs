//! An orbit camera: right-drag to orbit, middle-drag (or Shift + right-drag) to pan, scroll to
//! zoom, WASD to pan, F to focus on the selection, T for a top-down view.

use crate::state::{Built, Editor, Selection};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy_egui::input::{egui_wants_any_keyboard_input, egui_wants_any_pointer_input};

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera)
            .add_systems(Update, (
                mouse_controls.run_if(not(egui_wants_any_pointer_input)).run_if(not(resource_exists::<crate::NoInput>)),
                keyboard_controls.run_if(not(egui_wants_any_keyboard_input)).run_if(not(resource_exists::<crate::NoInput>)),
                place_camera,
            ).chain());
    }
}

#[derive(Component)]
pub struct Orbit {
    pub focus: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        // egui attaches to the first camera, so this one also draws the panels.
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: 50f32.to_radians(), far: 3000.0, ..default() }),
        Orbit { focus: Vec3::ZERO, yaw: 0.6, pitch: 0.9, distance: 420.0 },
        Transform::default(),
    ));
}

fn mouse_controls(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut orbit: Single<&mut Orbit>,
) {
    let d = motion.delta;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let panning = buttons.pressed(MouseButton::Middle) || (buttons.pressed(MouseButton::Right) && shift);
    if panning {
        let k = orbit.distance * 0.0015;
        pan(&mut orbit, Vec2::new(-d.x, -d.y) * k);
    } else if buttons.pressed(MouseButton::Right) {
        orbit.yaw -= d.x * 0.005;
        orbit.pitch = (orbit.pitch + d.y * 0.005).clamp(0.08, 1.55);
    }
    if scroll.delta.y != 0.0 {
        orbit.distance = (orbit.distance * (1.0 - scroll.delta.y * 0.1)).clamp(8.0, 1200.0);
    }
}

fn keyboard_controls(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    editor: Res<Editor>,
    built: Res<Built>,
    mut orbit: Single<&mut Orbit>,
) {
    let mut v = Vec2::ZERO;
    for (key, dir) in [(KeyCode::KeyW, Vec2::Y), (KeyCode::KeyS, Vec2::NEG_Y), (KeyCode::KeyA, Vec2::NEG_X), (KeyCode::KeyD, Vec2::X)] {
        if keys.pressed(key) {
            v += dir;
        }
    }
    if v != Vec2::ZERO {
        let speed = orbit.distance * 0.8 * time.delta_secs();
        pan(&mut orbit, Vec2::new(v.x, -v.y) * speed);
    }
    if keys.just_pressed(KeyCode::KeyT) {
        orbit.pitch = 1.55;
        orbit.yaw = 0.0;
    }
    if keys.just_pressed(KeyCode::KeyF)
        && let Some(at) = selection_position(&editor, &built)
    {
        orbit.focus = at;
        orbit.distance = orbit.distance.min(90.0);
    }
}

/// Move the focus across the ground, relative to the view.
fn pan(orbit: &mut Orbit, by: Vec2) {
    let right = Vec3::new(orbit.yaw.cos(), 0.0, -orbit.yaw.sin());
    let forward = Vec3::new(-orbit.yaw.sin(), 0.0, -orbit.yaw.cos());
    orbit.focus += right * by.x - forward * by.y;
}

fn place_camera(mut camera: Single<(&Orbit, &mut Transform)>, built: Res<Built>) {
    let (orbit, transform) = &mut *camera;
    let focus = orbit.focus.with_y(built.grid.height(orbit.focus.x, orbit.focus.z));
    // Yaw then pitch (no `looking_at`, which is unstable looking straight down).
    let rotation = Quat::from_rotation_y(orbit.yaw) * Quat::from_rotation_x(-orbit.pitch);
    **transform = Transform::from_translation(focus + rotation * Vec3::Z * orbit.distance).with_rotation(rotation);
}

/// Where the selected thing is, on the ground.
pub fn selection_position(editor: &Editor, built: &Built) -> Option<Vec3> {
    let m = &editor.map;
    let (x, z) = match editor.selection? {
        Selection::Point(i) => (m.points[i].x, m.points[i].z),
        Selection::Vehicle(i) => (m.vehicles[i].x, m.vehicles[i].z),
        Selection::Structure(i) => (m.structures[i].x, m.structures[i].z),
        Selection::Supply(i) => (m.supplies[i].x, m.supplies[i].z),
        Selection::Feature(i) => match &m.features[i] {
            shared::map::Feature::Plateau { x, z, .. } | shared::map::Feature::Lake { x, z, .. } => (*x, *z),
            f => {
                let p = crate::state::feature_path(f)?;
                (p[0][0], p[0][1])
            }
        },
        Selection::FeatureVertex(i, v) => {
            let p = crate::state::feature_path(&m.features[i])?;
            (p[v][0], p[v][1])
        }
    };
    Some(Vec3::new(x, built.grid.height(x, z), z))
}

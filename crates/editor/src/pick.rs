//! Selecting and dragging things with the mouse, plus keyboard shortcuts for editing.
//!
//! Left-click selects whatever is under the cursor (feature corners first, then vehicles,
//! supplies, points, structures, features) and dragging moves it across the ground. With a ridge / trench / road
//! selected, Ctrl-click adds a corner at the cursor.

use crate::state::{Built, Editor, Selection, feature_path, feature_path_mut};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::input::{egui_wants_any_keyboard_input, egui_wants_any_pointer_input};
use shared::map::Feature;

pub struct PickPlugin;

impl Plugin for PickPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Drag>()
            .add_systems(Update, (
                pick_and_drag.run_if(not(egui_wants_any_pointer_input)),
                shortcuts.run_if(not(egui_wants_any_keyboard_input)),
            )
                .run_if(not(resource_exists::<crate::NoInput>)));
    }
}

#[derive(Resource, Default)]
struct Drag {
    /// Offset from the cursor's ground point to the dragged thing, while dragging.
    offset: Option<Vec2>,
    /// When the terrain was last rebuilt during this drag (rebuilding is throttled).
    last_rebuild: f32,
}

/// Where the cursor points on the ground.
pub fn cursor_ground(
    window: &Window,
    camera: (&Camera, &GlobalTransform),
    built: &Built,
) -> Option<Vec3> {
    let cursor = window.cursor_position()?;
    let ray = camera.0.viewport_to_world(camera.1, cursor).ok()?;
    let far = ray.origin + *ray.direction * 3000.0;
    let t = built.grid.segment_hit(ray.origin, far)?;
    Some(ray.origin.lerp(far, t))
}

fn pick_and_drag(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform)>,
    built: Res<Built>,
    time: Res<Time>,
    mut editor: ResMut<Editor>,
    mut drag: ResMut<Drag>,
) {
    let Some(hit) = cursor_ground(&window, *camera, &built) else {
        return;
    };
    let at = Vec2::new(hit.x, hit.z);
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::SuperLeft);

    if buttons.just_pressed(MouseButton::Left) {
        // Ctrl-click with a path selected: add a corner there (after the nearest one).
        if ctrl
            && let Some(Selection::Feature(i) | Selection::FeatureVertex(i, _)) = editor.selection
            && editor.map.features.get(i).and_then(feature_path).is_some()
        {
            editor.checkpoint();
            let path = feature_path_mut(&mut editor.map.features[i]).unwrap();
            let nearest = (0..path.len()).min_by(|&a, &b| Vec2::from(path[a]).distance(at).total_cmp(&Vec2::from(path[b]).distance(at))).unwrap_or(0);
            let insert = if nearest + 1 == path.len() { path.len() } else { nearest + 1 };
            path.insert(insert, [at.x, at.y]);
            editor.selection = Some(Selection::FeatureVertex(i, insert));
            editor.changed();
            return;
        }
        editor.selection = pick(&editor, at);
        drag.offset = editor.selection.and_then(|s| position(&editor, s)).map(|p| p - at);
        if drag.offset.is_some() {
            editor.checkpoint();
        }
    }
    if buttons.pressed(MouseButton::Left)
        && let (Some(offset), Some(sel)) = (drag.offset, editor.selection)
    {
        let to = at + offset;
        if position(&editor, sel).is_some_and(|p| p.distance(to) > 0.05) {
            set_position(&mut editor, sel, to);
            editor.dirty = true;
            // Moving things reshapes the ground (flattening), so rebuild, but not every frame.
            if time.elapsed_secs() - drag.last_rebuild > 0.15 {
                drag.last_rebuild = time.elapsed_secs();
                editor.changed();
            }
        }
    }
    if buttons.just_released(MouseButton::Left) && drag.offset.take().is_some() {
        editor.changed();
    }
}

/// The thing nearest the cursor (within reach), if any.
fn pick(editor: &Editor, at: Vec2) -> Option<Selection> {
    let m = &editor.map;
    let near = |x: f32, z: f32, r: f32| Vec2::new(x, z).distance(at) < r;
    for (i, f) in m.features.iter().enumerate() {
        if let Some(path) = feature_path(f)
            && let Some(v) = path.iter().position(|c| near(c[0], c[1], 4.0))
        {
            return Some(Selection::FeatureVertex(i, v));
        }
    }
    if let Some(i) = m.vehicles.iter().position(|v| near(v.x, v.z, v.kind.half().z + 0.5)) {
        return Some(Selection::Vehicle(i));
    }
    // Supplies before points: crates and health packs sit inside the points' zones.
    let reach = |k: shared::map::SupplyKind| if k == shared::map::SupplyKind::Pad { shared::supply::PAD_RADIUS } else { 2.0 };
    if let Some(i) = m.supplies.iter().position(|s| near(s.x, s.z, reach(s.kind))) {
        return Some(Selection::Supply(i));
    }
    if let Some(i) = m.points.iter().position(|p| near(p.x, p.z, p.radius)) {
        return Some(Selection::Point(i));
    }
    if let Some(i) = m.structures.iter().position(|s| near(s.x, s.z, s.footprint().max(3.0))) {
        return Some(Selection::Structure(i));
    }
    for (i, f) in m.features.iter().enumerate() {
        let hit = match f {
            Feature::Plateau { x, z, radius, .. } | Feature::Lake { x, z, radius, .. } => near(*x, *z, *radius),
            f => {
                let path = feature_path(f).unwrap();
                shared::terrain::path_distance(path, at.x, at.y).0 < 5.0
            }
        };
        if hit {
            return Some(Selection::Feature(i));
        }
    }
    None
}

/// Where a selection is (x, z).
fn position(editor: &Editor, sel: Selection) -> Option<Vec2> {
    let m = &editor.map;
    Some(match sel {
        Selection::Point(i) => Vec2::new(m.points[i].x, m.points[i].z),
        Selection::Vehicle(i) => Vec2::new(m.vehicles[i].x, m.vehicles[i].z),
        Selection::Structure(i) => Vec2::new(m.structures[i].x, m.structures[i].z),
        Selection::Supply(i) => Vec2::new(m.supplies[i].x, m.supplies[i].z),
        Selection::Feature(i) => match &m.features[i] {
            Feature::Plateau { x, z, .. } | Feature::Lake { x, z, .. } => Vec2::new(*x, *z),
            f => Vec2::from(feature_path(f)?[0]),
        },
        Selection::FeatureVertex(i, v) => Vec2::from(feature_path(&m.features[i])?[v]),
    })
}

/// Move a selection to (x, z); a whole path moves with its first corner.
fn set_position(editor: &mut Editor, sel: Selection, to: Vec2) {
    let snap = |v: f32| (v * 2.0).round() / 2.0;
    let (x, z) = (snap(to.x), snap(to.y));
    let m = &mut editor.map;
    match sel {
        Selection::Point(i) => (m.points[i].x, m.points[i].z) = (x, z),
        Selection::Vehicle(i) => (m.vehicles[i].x, m.vehicles[i].z) = (x, z),
        Selection::Structure(i) => (m.structures[i].x, m.structures[i].z) = (x, z),
        Selection::Supply(i) => (m.supplies[i].x, m.supplies[i].z) = (x, z),
        Selection::Feature(i) => match &mut m.features[i] {
            Feature::Plateau { x: px, z: pz, .. } | Feature::Lake { x: px, z: pz, .. } => (*px, *pz) = (x, z),
            f => {
                let path = feature_path_mut(f).unwrap();
                let d = Vec2::new(x, z) - Vec2::from(path[0]);
                for c in path.iter_mut() {
                    *c = [c[0] + d.x, c[1] + d.y];
                }
            }
        },
        Selection::FeatureVertex(i, v) => {
            if let Some(path) = feature_path_mut(&mut m.features[i]) {
                path[v] = [x, z];
            }
        }
    }
}

fn shortcuts(keys: Res<ButtonInput<KeyCode>>, mut editor: ResMut<Editor>) {
    let cmd = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::SuperLeft) || keys.pressed(KeyCode::ControlRight) || keys.pressed(KeyCode::SuperRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace) {
        editor.delete_selection();
    }
    if cmd && keys.just_pressed(KeyCode::KeyZ) {
        if shift { editor.redo() } else { editor.undo() }
    }
    if cmd && keys.just_pressed(KeyCode::KeyS) {
        editor.save();
    }
    if keys.just_pressed(KeyCode::Escape) {
        editor.selection = None;
    }
}

//! How supplies look: ammo crates and vehicle pads (lit in the colour of the team they serve),
//! health packs (spinning, hidden while taken) and dropped ammo pouches. The rules are in
//! `shared::supply`.

use bevy::prelude::*;
use shared::conquest::{ControlPoint, PointState, Team};
use shared::map::SupplyKind;
use shared::protocol::Position;
use shared::supply::{AmmoPouch, PAD_RADIUS, SupplyState, supplies};

pub struct SuppliesViewPlugin;

impl Plugin for SuppliesViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_supplies)
            .add_systems(Update, (light_by_holder, show_medkits, spin, place_pouches))
            .add_observer(pouch_model);
    }
}

/// The part of supply `.0` that shows who it serves (a crate's band, a pad's ring).
#[derive(Component)]
struct HolderLight(usize);

/// Health pack `.0` (hidden while it's taken).
#[derive(Component)]
struct MedkitView(usize);

/// Turns slowly and bobs (health packs, pouches).
#[derive(Component)]
struct Spin {
    base_y: f32,
    phase: f32,
}

#[derive(Resource)]
struct SupplyAssets {
    /// Glow for "nobody's", Cobalt, Ember.
    neutral: Handle<StandardMaterial>,
    team: [Handle<StandardMaterial>; 2],
    pouch_mesh: Handle<Mesh>,
    pouch: Handle<StandardMaterial>,
}

fn glow(materials: &mut Assets<StandardMaterial>, color: Color, strength: f32) -> Handle<StandardMaterial> {
    materials.add(StandardMaterial { base_color: color, emissive: LinearRgba::from(color) * strength, ..default() })
}

fn spawn_supplies(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let neutral = glow(&mut materials, Color::srgb(0.55, 0.58, 0.6), 0.8);
    let team = [Team::Cobalt, Team::Ember].map(|t| glow(&mut materials, t.color(), 3.0));
    let pouch = glow(&mut materials, Color::srgb(0.95, 0.75, 0.2), 2.0);
    let pouch_mesh = meshes.add(Cuboid::new(0.34, 0.18, 0.24));

    let crate_body = materials.add(StandardMaterial { base_color: Color::srgb(0.24, 0.28, 0.24), perceptual_roughness: 0.8, ..default() });
    let brass = materials.add(StandardMaterial { base_color: Color::srgb(0.85, 0.68, 0.3), metallic: 0.8, perceptual_roughness: 0.35, ..default() });
    let white = materials.add(StandardMaterial { base_color: Color::srgb(0.92, 0.93, 0.95), perceptual_roughness: 0.5, ..default() });
    let cross = glow(&mut materials, Color::srgb(0.25, 1.0, 0.45), 3.0);
    let pad_plate = materials.add(StandardMaterial { base_color: Color::srgb(0.2, 0.22, 0.25), perceptual_roughness: 0.7, ..default() });

    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let round = meshes.add(Cylinder::new(0.05, 0.22));
    let hex = meshes.add(Cylinder::new(PAD_RADIUS, 0.12).mesh().resolution(6));
    let ring = meshes.add(Annulus::new(PAD_RADIUS - 0.35, PAD_RADIUS - 0.1));
    let chevron = meshes.add(Cuboid::new(0.4, 0.02, 1.6));

    for (i, s) in supplies().iter().enumerate() {
        let at = s.pos;
        match s.kind {
            SupplyKind::Ammo => {
                // A squat crate with a glowing band, and a few rounds standing on the lid.
                commands
                    .spawn((Name::new("Ammo crate"), Transform::from_translation(at), Visibility::default()))
                    .with_children(|p| {
                        p.spawn((Mesh3d(cube.clone()), MeshMaterial3d(crate_body.clone()), Transform::from_xyz(0.0, 0.3, 0.0).with_scale(Vec3::new(1.0, 0.6, 0.65))));
                        p.spawn((
                            HolderLight(i),
                            Mesh3d(cube.clone()),
                            MeshMaterial3d(neutral.clone()),
                            Transform::from_xyz(0.0, 0.42, 0.0).with_scale(Vec3::new(1.04, 0.08, 0.69)),
                        ));
                        for k in 0..4 {
                            let x = -0.3 + k as f32 * 0.2;
                            p.spawn((Mesh3d(round.clone()), MeshMaterial3d(brass.clone()), Transform::from_xyz(x, 0.71, 0.0)));
                        }
                    });
            }
            SupplyKind::Medkit | SupplyKind::BigMedkit => {
                let size = if s.kind == SupplyKind::BigMedkit { 1.35 } else { 1.0 };
                let base_y = at.y + 0.45 * size;
                commands
                    .spawn((
                        Name::new("Health pack"),
                        MedkitView(i),
                        Spin { base_y, phase: i as f32 },
                        Transform::from_translation(at.with_y(base_y)).with_scale(Vec3::splat(size)),
                        Visibility::default(),
                    ))
                    .with_children(|p| {
                        p.spawn((Mesh3d(cube.clone()), MeshMaterial3d(white.clone()), Transform::from_scale(Vec3::new(0.55, 0.32, 0.4))));
                        // A cross on both big faces.
                        for z in [-0.205, 0.205] {
                            p.spawn((Mesh3d(cube.clone()), MeshMaterial3d(cross.clone()), Transform::from_xyz(0.0, 0.0, z).with_scale(Vec3::new(0.3, 0.09, 0.02))));
                            p.spawn((Mesh3d(cube.clone()), MeshMaterial3d(cross.clone()), Transform::from_xyz(0.0, 0.0, z).with_scale(Vec3::new(0.09, 0.24, 0.02))));
                        }
                    });
            }
            SupplyKind::Pad => {
                // A hexagonal plate with a glowing rim and chevrons pointing in.
                commands
                    .spawn((Name::new("Vehicle pad"), Transform::from_translation(at), Visibility::default()))
                    .with_children(|p| {
                        p.spawn((Mesh3d(hex.clone()), MeshMaterial3d(pad_plate.clone()), Transform::from_xyz(0.0, 0.0, 0.0)));
                        p.spawn((
                            HolderLight(i),
                            Mesh3d(ring.clone()),
                            MeshMaterial3d(neutral.clone()),
                            Transform::from_xyz(0.0, 0.075, 0.0).with_rotation(Quat::from_rotation_x(-core::f32::consts::FRAC_PI_2)),
                        ));
                        for k in 0..6 {
                            let yaw = k as f32 * core::f32::consts::TAU / 6.0;
                            let rot = Quat::from_rotation_y(yaw);
                            p.spawn((
                                HolderLight(i),
                                Mesh3d(chevron.clone()),
                                MeshMaterial3d(neutral.clone()),
                                Transform::from_translation(rot * Vec3::new(0.0, 0.075, PAD_RADIUS - 1.6)).with_rotation(rot),
                            ));
                        }
                    });
            }
        }
    }
    commands.insert_resource(SupplyAssets { neutral, team, pouch_mesh, pouch });
}

/// Crates and pads glow in the colour of the team holding their point.
fn light_by_holder(
    points: Query<(&ControlPoint, &PointState), Changed<PointState>>,
    mut lights: Query<(&HolderLight, &mut MeshMaterial3d<StandardMaterial>)>,
    assets: Res<SupplyAssets>,
) {
    for (cp, state) in &points {
        for (light, mut mat) in &mut lights {
            if supplies()[light.0].point == cp.0 as usize {
                mat.0 = state.owner.map_or(assets.neutral.clone(), |t| assets.team[t.index()].clone());
            }
        }
    }
}

fn show_medkits(state: Query<&SupplyState, Changed<SupplyState>>, mut packs: Query<(&MedkitView, &mut Visibility)>) {
    let Ok(state) = state.single() else {
        return;
    };
    for (pack, mut vis) in &mut packs {
        *vis = if state.is_taken(pack.0) { Visibility::Hidden } else { Visibility::Inherited };
    }
}

fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform), Without<AmmoPouch>>) {
    let t = time.elapsed_secs();
    for (spin, mut tf) in &mut q {
        tf.rotation = Quat::from_rotation_y(t * 1.2 + spin.phase);
        tf.translation.y = spin.base_y + (t * 2.0 + spin.phase).sin() * 0.08;
    }
}

fn pouch_model(trigger: On<Add<AmmoPouch>>, assets: Res<SupplyAssets>, mut commands: Commands) {
    commands.entity(trigger.entity).insert((
        Mesh3d(assets.pouch_mesh.clone()),
        MeshMaterial3d(assets.pouch.clone()),
        Transform::default(),
        Visibility::default(),
    ));
}

/// Pouches lie where the server put them, turning slowly so they catch the eye.
fn place_pouches(time: Res<Time>, mut q: Query<(Entity, &Position, &mut Transform), With<AmmoPouch>>) {
    let t = time.elapsed_secs();
    for (e, pos, mut tf) in &mut q {
        let phase = (e.index_u32() % 17) as f32;
        tf.translation = pos.0 + Vec3::Y * (0.25 + (t * 2.5 + phase).sin() * 0.05);
        tf.rotation = Quat::from_rotation_y(t * 1.5 + phase);
    }
}

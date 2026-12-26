//! The 3D view of the map: terrain and blocks built exactly as the game builds them (rebuilt when
//! the map changes), tinted by the active overlay, plus gizmos for everything you can edit.

use crate::overlay::Overlay;
use crate::state::{Built, Editor, Selection, feature_path};
use bevy::asset::RenderAssetUsages;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use core::f32::consts::FRAC_PI_2;
use shared::conquest::Team;
use shared::map::Feature;

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, (rebuild, draw_gizmos).chain());
    }
}

pub const SKY: Color = Color::srgb(0.53, 0.70, 0.86);

/// Everything spawned from the map; replaced on rebuild.
#[derive(Component)]
struct MapGeometry;

#[derive(Resource)]
struct SceneAssets {
    terrain_material: Handle<StandardMaterial>,
    water_material: Handle<StandardMaterial>,
    cube: Handle<Mesh>,
    palette: Vec<Handle<StandardMaterial>>,
}

/// Block colours, indexed by `Block::palette` (the same as the game's).
const PALETTE: [Color; shared::level::PALETTE_COUNT] = [
    Color::srgb(0.32, 0.36, 0.42),
    Color::srgb(0.85, 0.55, 0.20),
    Color::srgb(0.22, 0.26, 0.33),
    Color::srgb(0.20, 0.75, 0.80),
    Color::srgb(0.62, 0.64, 0.58),
    Color::srgb(0.47, 0.52, 0.45),
    Color::srgb(0.75, 0.72, 0.62),
    Color::srgb(0.66, 0.60, 0.44),
    Color::srgb(0.48, 0.46, 0.43),
    Color::srgb(0.55, 0.55, 0.52),
    Color::srgb(0.70, 0.68, 0.62), // house walls: pale render
    Color::srgb(0.36, 0.34, 0.32), // floors and stairs
    Color::srgb(0.58, 0.52, 0.42), // compound walls: rammed earth
    Color::srgb(0.44, 0.50, 0.48), // cladding
    Color::srgb(0.78, 0.78, 0.74), // prefab panels
    Color::srgb(0.26, 0.27, 0.29), // steelwork
    Color::srgb(0.58, 0.24, 0.18), // containers
    Color::srgb(0.20, 0.36, 0.52),
    Color::srgb(0.30, 0.44, 0.30),
    Color::srgb(0.72, 0.55, 0.22),
    Color::srgb(0.46, 0.36, 0.32), // tree trunks
];

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    editor: Res<Editor>,
) {
    commands.insert_resource(ClearColor(SKY));
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.75, 0.82, 1.0), brightness: 900.0, ..default() });
    commands.spawn((
        DirectionalLight { illuminance: 9_000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(30.0, 60.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 600.0, ..default() }.build(),
    ));
    let palette = PALETTE
        .iter()
        .map(|&base_color| materials.add(StandardMaterial { base_color, perceptual_roughness: 0.9, ..default() }))
        .collect();
    commands.insert_resource(SceneAssets {
        terrain_material: materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, ..default() }),
        water_material: materials.add(water_material()),
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        palette,
    });
    // Built once here; `rebuild` keeps it up to date.
    commands.insert_resource(Built::new(&editor.map, editor.revision));
}

fn rebuild(
    editor: Res<Editor>,
    mut built: ResMut<Built>,
    overlay: Res<Overlay>,
    assets: Res<SceneAssets>,
    old: Query<Entity, With<MapGeometry>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut last_overlay: Local<u64>,
    mut first: Local<bool>,
    mut commands: Commands,
) {
    let map_changed = built.revision != editor.revision;
    if *first && !map_changed && *last_overlay == overlay.revision {
        return;
    }
    *first = true;
    if map_changed {
        *built = Built::new(&editor.map, editor.revision);
    }
    *last_overlay = overlay.revision;
    for e in &old {
        commands.entity(e).despawn();
    }
    commands.spawn((
        MapGeometry,
        Mesh3d(meshes.add(terrain_mesh(&built.grid, &overlay))),
        MeshMaterial3d(assets.terrain_material.clone()),
    ));
    let water = shared::terrain::water_surface(&built.grid);
    if !water.is_empty() {
        commands.spawn((MapGeometry, Mesh3d(meshes.add(water_mesh(&water))), MeshMaterial3d(assets.water_material.clone())));
    }
    for block in &built.blocks {
        commands.spawn((
            MapGeometry,
            Mesh3d(assets.cube.clone()),
            MeshMaterial3d(assets.palette[block.palette as usize % assets.palette.len()].clone()),
            Transform::from_translation(block.center).with_scale(block.half_size * 2.0),
        ));
    }
}

/// Water: the colour is in the vertices (by depth, as in the game), still rather than animated.
fn water_material() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.2,
        reflectance: 0.3,
        ..default()
    }
}

/// The water's surface: the same sheet the game draws, coloured by depth.
fn water_mesh(surface: &[shared::terrain::WaterVertex]) -> Mesh {
    let positions: Vec<[f32; 3]> = surface.iter().map(|v| v.pos.to_array()).collect();
    let colors: Vec<[f32; 4]> = surface
        .iter()
        .map(|v| {
            let [r, g, b, a] = shared::terrain::water_tint(v.depth);
            // Vertex colours are linear.
            LinearRgba::from(Color::srgba(r, g, b, a)).to_f32_array()
        })
        .collect();
    let count = positions.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; positions.len()])
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32((0..count).collect()))
}

/// The terrain, flat-shaded and coloured like the game's, tinted by the overlay if there is one.
fn terrain_mesh(g: &shared::terrain::Grid, overlay: &Overlay) -> Mesh {
    let p = |ix: usize, iz: usize| Vec3::new(g.origin + ix as f32 * g.cell, g.at(ix, iz), g.origin + iz as f32 * g.cell);
    let cells = g.n - 1;
    let heat = overlay.current();
    // The advantage map is signed: green for strong positions, red for death traps.
    let signed = overlay.mode == crate::overlay::OverlayMode::Advantage;
    let mut positions = Vec::with_capacity(cells * cells * 6);
    let mut normals = Vec::with_capacity(cells * cells * 6);
    let mut colors = Vec::with_capacity(cells * cells * 6);
    for ix in 0..cells {
        for iz in 0..cells {
            let (a, b, c, d) = (p(ix, iz), p(ix + 1, iz), p(ix, iz + 1), p(ix + 1, iz + 1));
            for tri in [[a, c, b], [b, c, d]] {
                let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
                let centre = (tri[0] + tri[1] + tri[2]) / 3.0;
                let mut color = ground_color(centre.y, n.y);
                if let Some(map) = heat {
                    let v = map.at(centre.x, centre.z);
                    color = if signed {
                        // Untinted where it's even (or nothing happened).
                        let tint = if v > 0.0 { Vec3::new(0.15, 0.95, 0.35) } else { Vec3::new(0.95, 0.15, 0.12) };
                        color.lerp(tint, 0.85 * v.abs().sqrt())
                    } else {
                        color.lerp(heat_color(v), 0.75 * v.sqrt().max(0.15))
                    };
                }
                let lin = Color::srgb(color.x, color.y, color.z).to_linear();
                for v in tri {
                    positions.push(v.to_array());
                    normals.push(n.to_array());
                    colors.push([lin.red, lin.green, lin.blue, 1.0]);
                }
            }
        }
    }
    let count = positions.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32((0..count).collect()))
}

fn ground_color(height: f32, up: f32) -> Vec3 {
    let sand = Vec3::new(0.62, 0.58, 0.42);
    let grass = Vec3::new(0.33, 0.47, 0.30);
    let high_grass = Vec3::new(0.42, 0.50, 0.32);
    let rock = Vec3::new(0.45, 0.44, 0.42);
    let base = if height < -9.0 {
        sand.lerp(grass, ((height + 12.0) / 3.0).clamp(0.0, 1.0))
    } else {
        grass.lerp(high_grass, ((height - 2.0) / 12.0).clamp(0.0, 1.0))
    };
    base.lerp(rock, ((0.82 - up) / 0.14).clamp(0.0, 1.0))
}

/// Blue (low) through yellow to red (high).
pub fn heat_color(v: f32) -> Vec3 {
    let v = v.clamp(0.0, 1.0);
    if v < 0.5 {
        Vec3::new(0.15, 0.35, 0.95).lerp(Vec3::new(0.95, 0.85, 0.15), v * 2.0)
    } else {
        Vec3::new(0.95, 0.85, 0.15).lerp(Vec3::new(0.95, 0.15, 0.1), (v - 0.5) * 2.0)
    }
}

const SELECTED: Color = Color::srgb(1.0, 0.95, 0.2);

fn draw_gizmos(editor: Res<Editor>, built: Res<Built>, mut gizmos: Gizmos) {
    let ground = |x: f32, z: f32| Vec3::new(x, built.grid.height(x, z) + 0.3, z);
    let flat = |at: Vec3| Isometry3d::new(at, Quat::from_rotation_x(FRAC_PI_2));
    let sel = editor.selection;

    // Control points: their capture rings and flagpoles, in their team's colour.
    for (i, p) in built.points.iter().enumerate() {
        let color = if sel == Some(Selection::Point(i)) {
            SELECTED
        } else {
            p.home.map_or(Color::WHITE, Team::color)
        };
        gizmos.circle(flat(p.pos + Vec3::Y * 0.3), p.radius, color);
        gizmos.line(p.pos, p.pos + Vec3::Y * (p.flag_height + 9.0), color);
    }

    // Vehicles: their collision boxes, and an arrow the way they face.
    for (i, (kind, pos, yaw)) in shared::vehicle::vehicle_spawns_in(&editor.map, &built.grid).into_iter().enumerate() {
        let color = if sel == Some(Selection::Vehicle(i)) { SELECTED } else { Color::srgb(0.9, 0.5, 1.0) };
        let rot = Quat::from_rotation_y(yaw);
        gizmos.cube(Transform::from_translation(pos).with_rotation(rot).with_scale(kind.half() * 2.0), color);
        gizmos.arrow(pos, pos + rot * Vec3::NEG_Z * (kind.half().z + 3.0), color);
    }

    // Supplies: crates orange, health packs green, pads as hexagons; on whatever floor they rest.
    for (i, s) in shared::supply::supplies_in(&editor.map, &built.grid, &built.blocks).iter().enumerate() {
        let selected = sel == Some(Selection::Supply(i));
        let at = s.pos + Vec3::Y * 0.3;
        match s.kind {
            shared::map::SupplyKind::Pad => {
                let color = if selected { SELECTED } else { Color::srgb(0.3, 0.9, 1.0) };
                let ring = (0..=6).map(|k| {
                    let a = k as f32 * core::f32::consts::TAU / 6.0;
                    at + Vec3::new(a.cos(), 0.0, a.sin()) * shared::supply::PAD_RADIUS
                });
                gizmos.linestrip(ring, color);
            }
            kind => {
                let color = if selected {
                    SELECTED
                } else if kind == shared::map::SupplyKind::Ammo {
                    Color::srgb(1.0, 0.6, 0.15)
                } else {
                    Color::srgb(0.3, 1.0, 0.45)
                };
                gizmos.cube(Transform::from_translation(at + Vec3::Y * 0.2).with_scale(Vec3::splat(1.0)), color);
                gizmos.line(at, at + Vec3::Y * 4.0, color);
            }
        }
    }

    // Structures: their footprints.
    for (i, s) in editor.map.structures.iter().enumerate() {
        let color = if sel == Some(Selection::Structure(i)) { SELECTED } else { Color::srgba(1.0, 1.0, 1.0, 0.5) };
        let at = ground(s.x, s.z);
        match s.kind {
            shared::map::StructureKind::Rocks | shared::map::StructureKind::Tower | shared::map::StructureKind::Bunker => {
                gizmos.circle(flat(at), s.footprint(), color);
            }
            _ => {
                let (w, d) = s.extent();
                gizmos.rect(flat(at), Vec2::new(w.max(0.5), d.max(0.5)), color);
            }
        }
    }

    // Features: paths drawn along the ground, corners as dots.
    for (i, f) in editor.map.features.iter().enumerate() {
        let selected = matches!(sel, Some(Selection::Feature(j)) | Some(Selection::FeatureVertex(j, _)) if j == i);
        let color = if selected {
            SELECTED
        } else {
            match f {
                Feature::Ridge { .. } => Color::srgb(0.75, 0.5, 0.25),
                Feature::Trench { .. } => Color::srgb(0.3, 0.6, 1.0),
                Feature::Road { .. } => Color::srgb(0.85, 0.85, 0.85),
                Feature::Plateau { .. } => Color::srgb(0.6, 0.9, 0.5),
                Feature::River { .. } | Feature::Lake { .. } => Color::srgb(0.2, 0.5, 1.0),
                Feature::Land { .. } => Color::srgb(0.9, 0.8, 0.45),
            }
        };
        match f {
            Feature::Plateau { x, z, radius, .. } | Feature::Lake { x, z, radius, .. } => {
                gizmos.circle(flat(ground(*x, *z)), *radius, color);
            }
            _ => {
                let path = feature_path(f).unwrap();
                for seg in path.windows(2) {
                    let (a, b) = (Vec2::from(seg[0]), Vec2::from(seg[1]));
                    let steps = (a.distance(b) / 3.0).ceil().max(1.0) as usize;
                    for k in 0..steps {
                        let p = a.lerp(b, k as f32 / steps as f32);
                        let q = a.lerp(b, (k + 1) as f32 / steps as f32);
                        gizmos.line(ground(p.x, p.y) + Vec3::Y, ground(q.x, q.y) + Vec3::Y, color);
                    }
                }
                for (v, corner) in path.iter().enumerate() {
                    let c = if sel == Some(Selection::FeatureVertex(i, v)) { SELECTED } else { color };
                    gizmos.sphere(Isometry3d::from_translation(ground(corner[0], corner[1]) + Vec3::Y), 1.2, c);
                }
            }
        }
    }

    // The test range, and the playable area's edge.
    let tr = editor.map.test_range;
    gizmos.circle(flat(ground(tr.x, tr.z)), tr.radius, Color::srgba(0.4, 1.0, 0.4, 0.4));
    let inner = editor.map.half_size - editor.map.terrain.edge_width;
    gizmos.rect(flat(Vec3::new(0.0, 0.0, 0.0)), Vec2::splat(inner * 2.0), Color::srgba(1.0, 0.3, 0.3, 0.35));
}

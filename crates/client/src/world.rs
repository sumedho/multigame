//! Static scenery: sky, lighting, ground and the level's blocks. Flat-shaded low-poly look.

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use shared::level;

pub struct WorldPlugin;

/// Sky colour, also used for fog so distant blocks fade into the horizon.
pub const SKY: Color = Color::srgb(0.53, 0.70, 0.86);

/// Sci-fi-ish palette, indexed by `Block::palette`.
const PALETTE: [Color; 13] = [
    Color::srgb(0.32, 0.36, 0.42), // bunker: gunmetal
    Color::srgb(0.85, 0.55, 0.20), // bunker steps: hazard orange
    Color::srgb(0.22, 0.26, 0.33), // tower: dark slate
    Color::srgb(0.20, 0.75, 0.80), // tower steps: cyan
    Color::srgb(0.62, 0.64, 0.58), // crates…
    Color::srgb(0.47, 0.52, 0.45),
    Color::srgb(0.75, 0.72, 0.62),
    Color::srgb(0.66, 0.60, 0.44), // sandbags
    Color::srgb(0.48, 0.46, 0.43), // rock
    Color::srgb(0.55, 0.55, 0.52), // ruins: weathered concrete
    Color::srgb(0.70, 0.68, 0.62), // house walls: pale render
    Color::srgb(0.36, 0.34, 0.32), // floors and stairs
    Color::srgb(0.58, 0.52, 0.42), // compound walls: rammed earth
];

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(SKY))
            .insert_resource(DirectionalLightShadowMap { size: 2048 })
            .add_systems(Startup, spawn_world)
            .add_systems(Update, (show_rubble, fly_debris));
    }
}

fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.75, 0.82, 1.0),
        // Fairly strong, so faces turned away from the sun still show their colour (team colours
        // must read from any side).
        brightness: 1100.0,
        ..default()
    });
    commands.spawn((
        DirectionalLight { illuminance: 9_000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(30.0, 60.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 160.0, ..default() }.build(),
    ));

    // The terrain: a faceted low-poly mesh from the same height grid the simulation uses.
    let ground = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, ..default() });
    commands.spawn((Name::new("Terrain"), Mesh3d(meshes.add(terrain_mesh())), MeshMaterial3d(ground)));

    // Rivers, lakes and the sea: a translucent surface.
    let water = shared::terrain::water_triangles(shared::terrain::grid());
    if !water.is_empty() {
        use bevy::asset::RenderAssetUsages;
        use bevy::mesh::{Indices, PrimitiveTopology};
        let count = water.len() as u32;
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; water.len()])
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, water)
            .with_inserted_indices(Indices::U32((0..count).collect()));
        let material = materials.add(StandardMaterial {
            base_color: Color::srgba(0.12, 0.38, 0.58, 0.72),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.15,
            reflectance: 0.6,
            ..default()
        });
        commands.spawn((Name::new("Water"), Mesh3d(meshes.add(mesh)), MeshMaterial3d(material)));
    }

    let palette: Vec<_> = PALETTE
        .iter()
        .map(|&base_color| {
            materials.add(StandardMaterial { base_color, perceptual_roughness: 0.9, ..default() })
        })
        .collect();
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let pile = materials.add(StandardMaterial { base_color: Color::srgb(0.42, 0.40, 0.37), perceptual_roughness: 1.0, ..default() });
    commands.insert_resource(RubbleAssets { cube: cube.clone(), palette: palette.clone(), pile });
    // A thin glowing band just below the top of the big structures (bunkers, walls, the tower), so
    // they aren't featureless slabs and read as sci-fi from a distance. Cosmetic only.
    let trim = materials.add(StandardMaterial {
        base_color: Color::srgb(0.2, 0.85, 0.95),
        emissive: LinearRgba::rgb(0.3, 2.2, 2.6),
        ..default()
    });
    // Lights inside the houses (their walls and floors shut out the sun): one per floor, soft
    // and cool, no shadows (cheap).
    for st in shared::map::map().structures.iter().filter(|st| st.kind == "house") {
        let ground = shared::terrain::height(st.x, st.z);
        for floor in 0..2 {
            commands.spawn((
                PointLight {
                    color: Color::srgb(0.85, 0.95, 1.0),
                    intensity: 120_000.0,
                    range: 14.0,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_xyz(st.x, ground + 2.6 + floor as f32 * 3.2, st.z),
            ));
        }
    }
    for (i, block) in shared::movement::level_blocks().iter().enumerate() {
        commands.spawn((
            BlockView(i),
            Mesh3d(cube.clone()),
            MeshMaterial3d(palette[block.palette as usize % palette.len()].clone()),
            Transform::from_translation(block.center).with_scale(block.half_size * 2.0),
        ));
        let structure = matches!(block.palette, 0 | 2);
        if structure && block.half_size.y > 0.8 && block.half_size.x.max(block.half_size.z) > 1.5 {
            let top = block.center + Vec3::Y * (block.half_size.y - 0.3);
            commands.spawn((
                BlockView(i),
                Mesh3d(cube.clone()),
                MeshMaterial3d(trim.clone()),
                Transform::from_translation(top)
                    .with_scale(Vec3::new(block.half_size.x * 2.0 + 0.06, 0.14, block.half_size.z * 2.0 + 0.06)),
            ));
        }
    }
}

/// Draws level block `.0` (hidden once it's destroyed).
#[derive(Component)]
struct BlockView(usize);

/// A low heap of rubble where block `.0` stood (cosmetic: you walk through it).
#[derive(Component)]
struct RubblePile(usize);

/// A chunk thrown out of a destroyed block. Cosmetic.
#[derive(Component)]
struct Debris {
    vel: Vec3,
    spin: Vec3,
    age: f32,
}

#[derive(Resource)]
struct RubbleAssets {
    cube: Handle<Mesh>,
    palette: Vec<Handle<StandardMaterial>>,
    pile: Handle<StandardMaterial>,
}

/// Hide blocks that have been blown up, and throw some debris about; bring them all back for a
/// new round.
fn show_rubble(
    rubble: Query<&level::Rubble, Changed<level::Rubble>>,
    mut views: Query<(&BlockView, &mut Visibility)>,
    piles: Query<(Entity, &RubblePile)>,
    mut seen: Local<level::Rubble>,
    assets: Res<RubbleAssets>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut commands: Commands,
) {
    let Some(rubble) = rubble.iter().next() else {
        return;
    };
    let blocks = shared::movement::level_blocks();
    for (view, mut visibility) in &mut views {
        visibility.set_if_neq(if rubble.is_destroyed(view.0) { Visibility::Hidden } else { Visibility::Inherited });
    }
    for (e, pile) in &piles {
        if !rubble.is_destroyed(pile.0) {
            commands.entity(e).despawn();
        }
    }
    let mut seed = 0x2545_f491u32;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0
    };
    let mut loudest: Option<Vec3> = None;
    // Joining a round in progress: just show what's already down, without the fireworks.
    let fresh = rubble.count().saturating_sub(seen.count());
    let effects = fresh <= 40;
    for (i, b) in blocks.iter().enumerate() {
        if !rubble.is_destroyed(i) || seen.is_destroyed(i) {
            continue;
        }
        if effects {
            loudest.get_or_insert(b.center);
        }
        let material = assets.palette[b.palette as usize % assets.palette.len()].clone();
        // Chunks: more for bigger blocks.
        let volume = (b.half_size * 2.0).element_product();
        let chunks = if effects { (volume * 1.5).clamp(3.0, 10.0) as usize } else { 0 };
        for _ in 0..chunks {
            let offset = (Vec3::new(rand(), rand(), rand()) * 2.0 - 1.0) * b.half_size;
            let size = 0.15 + rand() * 0.45;
            commands.spawn((
                Debris {
                    vel: Vec3::new(rand() * 8.0 - 4.0, 2.0 + rand() * 6.0, rand() * 8.0 - 4.0),
                    spin: Vec3::new(rand(), rand(), rand()) * 8.0,
                    age: 0.0,
                },
                Mesh3d(assets.cube.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(b.center + offset).with_scale(Vec3::splat(size)),
            ));
        }
        // What was standing on the ground leaves a low heap.
        let a = b.aabb();
        let ground = shared::terrain::height(b.center.x, b.center.z);
        if a.min.y < ground + 0.5 {
            let size = Vec3::new(b.half_size.x * 2.0 + 0.4, 0.35, b.half_size.z * 2.0 + 0.4);
            commands.spawn((
                RubblePile(i),
                Mesh3d(assets.cube.clone()),
                MeshMaterial3d(assets.pile.clone()),
                Transform::from_translation(b.center.with_y(ground + 0.1)).with_scale(size),
            ));
        }
    }
    if let Some(at) = loudest {
        sfx.write(crate::sound::PlaySfx::at(crate::sound::Sfx::Crumble, at));
    }
    *seen = rubble.clone();
}

/// Debris arcs, tumbles, lands and sinks out of sight.
fn fly_debris(time: Res<Time>, mut debris: Query<(Entity, &mut Debris, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (e, mut d, mut t) in &mut debris {
        d.age += dt;
        if d.age > 4.0 {
            commands.entity(e).despawn();
            continue;
        }
        let ground = shared::terrain::height(t.translation.x, t.translation.z) + t.scale.y * 0.5;
        if t.translation.y > ground || d.vel.y > 0.0 {
            d.vel.y -= 18.0 * dt;
            t.translation += d.vel * dt;
            let spin = d.spin * dt;
            t.rotate(Quat::from_euler(EulerRot::XYZ, spin.x, spin.y, spin.z));
        } else {
            // Landed: settle, then sink away.
            t.translation.y = ground - (d.age - 2.5).max(0.0) * 0.4;
            d.vel = Vec3::ZERO;
        }
    }
}

/// Fog component for the camera, matched to the sky.
pub fn fog() -> DistanceFog {
    DistanceFog {
        color: SKY,
        falloff: FogFalloff::Linear { start: 120.0, end: 420.0 },
        ..default()
    }
}

/// A flat-shaded (every triangle its own vertices) mesh of the terrain grid, coloured by height
/// and steepness: sandy hollows, grassy slopes, rocky peaks and banks.
fn terrain_mesh() -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    let g = shared::terrain::grid();
    let p = |ix: usize, iz: usize| Vec3::new(g.origin + ix as f32 * g.cell, g.at(ix, iz), g.origin + iz as f32 * g.cell);
    let cells = g.n - 1;
    let mut positions = Vec::with_capacity(cells * cells * 6);
    let mut normals = Vec::with_capacity(cells * cells * 6);
    let mut colors = Vec::with_capacity(cells * cells * 6);
    for ix in 0..cells {
        for iz in 0..cells {
            let (a, b, c, d) = (p(ix, iz), p(ix + 1, iz), p(ix, iz + 1), p(ix + 1, iz + 1));
            for tri in [[a, c, b], [b, c, d]] {
                let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
                let centre = (tri[0] + tri[1] + tri[2]) / 3.0;
                // A little per-triangle variation, so the low-poly facets read.
                let jitter = (((centre.x * 12.9898 + centre.z * 78.233).sin() * 43758.547).fract() - 0.5) * 0.05;
                let color = ground_color(centre.y, n.y, jitter);
                for v in tri {
                    positions.push(v.to_array());
                    normals.push(n.to_array());
                    colors.push(color);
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

fn ground_color(height: f32, up: f32, jitter: f32) -> [f32; 4] {
    let sand = Vec3::new(0.62, 0.58, 0.42);
    let grass = Vec3::new(0.33, 0.47, 0.30);
    let high_grass = Vec3::new(0.42, 0.50, 0.32);
    let rock = Vec3::new(0.45, 0.44, 0.42);
    let base = if height < -9.0 {
        sand.lerp(grass, ((height + 12.0) / 3.0).clamp(0.0, 1.0))
    } else {
        grass.lerp(high_grass, ((height - 2.0) / 12.0).clamp(0.0, 1.0))
    };
    // Steep ground is bare rock: from ~35 degrees, fully rock by ~47.
    let c = base.lerp(rock, ((0.82 - up) / 0.14).clamp(0.0, 1.0)) + Vec3::splat(jitter);
    let c = Color::srgb(c.x, c.y, c.z).to_linear();
    [c.red, c.green, c.blue, 1.0]
}

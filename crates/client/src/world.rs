//! Static scenery: sky, lighting, ground and the level's blocks. Flat-shaded low-poly look.

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use shared::level;

use crate::block::{BlockMaterial, Style, block_material};
use crate::look::look;

pub struct WorldPlugin;

/// Sci-fi-ish palette, indexed by `Block::palette`: colour, surface style (see `block.rs`), edge
/// wear, grime at the bottom, and the seams' / alternate bands' colour multiplier.
fn palette() -> [BlockMaterial; level::PALETTE_COUNT] {
    let m = |r, g, b, style, wear, grime, accent: [f32; 3]| block_material(Color::srgb(r, g, b), style, wear, grime, Vec3::from(accent));
    [
        m(0.32, 0.36, 0.42, Style::Panels(2.4), 0.8, 0.6, [0.6, 0.6, 0.65]), // bunker: gunmetal
        m(0.85, 0.55, 0.20, Style::Plain, 0.6, 0.3, [1.0; 3]),                 // bunker steps: hazard orange
        m(0.22, 0.26, 0.33, Style::Panels(2.0), 0.8, 0.5, [0.6, 0.6, 0.7]),    // tower: dark slate
        m(0.20, 0.75, 0.80, Style::Plain, 0.4, 0.2, [1.0; 3]),                 // tower steps: cyan
        m(0.62, 0.64, 0.58, Style::Panels(0.6), 1.0, 0.4, [0.55; 3]),          // crates…
        m(0.47, 0.52, 0.45, Style::Panels(0.6), 1.0, 0.4, [0.55; 3]),
        m(0.75, 0.72, 0.62, Style::Panels(0.6), 1.0, 0.4, [0.55; 3]),
        m(0.66, 0.60, 0.44, Style::Bags(0.28), 0.2, 0.3, [0.72, 0.68, 0.6]),   // sandbags
        m(0.50, 0.47, 0.43, Style::Rock, 0.7, 0.4, [0.86, 0.84, 0.82]),        // rock
        m(0.56, 0.56, 0.53, Style::Panels(1.6), 0.9, 0.9, [0.7, 0.7, 0.68]),   // ruins: weathered concrete
        m(0.72, 0.70, 0.64, Style::Plain, 0.3, 0.8, [1.0; 3]),                 // house walls: pale render
        m(0.36, 0.34, 0.32, Style::Panels(1.0), 0.5, 0.0, [0.75; 3]),          // floors and stairs
        m(0.58, 0.52, 0.42, Style::Bands(0.45), 0.6, 0.7, [0.86, 0.8, 0.72]),  // compound walls: rammed earth
        m(0.44, 0.50, 0.48, Style::Ribs(0.3), 0.7, 0.7, [0.8; 3]),             // cladding (hangars, depots)
        m(0.78, 0.78, 0.74, Style::Panels(1.2), 0.5, 0.8, [0.72; 3]),          // prefab panels (habs)
        m(0.26, 0.27, 0.29, Style::Plain, 0.9, 0.2, [1.0; 3]),                 // steelwork
        m(0.58, 0.24, 0.18, Style::Ribs(0.25), 0.8, 0.5, [0.8; 3]),            // containers: rust red…
        m(0.20, 0.36, 0.52, Style::Ribs(0.25), 0.8, 0.5, [0.8; 3]),            // …blue
        m(0.30, 0.44, 0.30, Style::Ribs(0.25), 0.8, 0.5, [0.8; 3]),            // …green
        m(0.72, 0.55, 0.22, Style::Ribs(0.25), 0.8, 0.5, [0.8; 3]),            // …ochre
        m(0.38, 0.30, 0.31, Style::Plain, 0.2, 0.2, [1.0; 3]),                 // tree trunks (their debris)
    ]
}

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(look().horizon))
            .insert_resource(DirectionalLightShadowMap { size: 2048 })
            .add_systems(Startup, spawn_world)
            .add_observer(grade_camera)
            .add_systems(Update, (show_rubble, fly_debris, apply_graphics));
    }
}

/// Follow the graphics setting (at startup, and when it's changed in the menu): the sun's
/// shadows, and bloom and anti-aliasing on the game camera.
fn apply_graphics(
    settings: Res<crate::settings::Settings>,
    mut applied: Local<Option<crate::settings::Graphics>>,
    mut suns: Query<(&mut DirectionalLight, &mut bevy::light::CascadeShadowConfig)>,
    cameras: Query<Entity, With<crate::player::FpsCamera>>,
    mut commands: Commands,
) {
    let graphics = settings.graphics();
    if *applied == Some(graphics) || suns.is_empty() || cameras.is_empty() {
        return;
    }
    *applied = Some(graphics);
    for (mut sun, mut cascades) in &mut suns {
        sun.shadow_maps_enabled = graphics.shadow_cascades() > 0;
        *cascades = CascadeShadowConfigBuilder {
            maximum_distance: SHADOW_DISTANCE,
            num_cascades: graphics.shadow_cascades().max(1),
            ..default()
        }
        .build();
    }
    for camera in &cameras {
        let mut camera = commands.entity(camera);
        // Never MSAA: the decals need it off. SMAA instead.
        camera.insert(Msaa::Off);
        if graphics.bloom() {
            camera.insert(bevy::post_process::bloom::Bloom::NATURAL);
        } else {
            camera.remove::<bevy::post_process::bloom::Bloom>();
        }
        if graphics.smaa() {
            camera.insert(bevy::anti_alias::smaa::Smaa::default());
        } else {
            camera.remove::<bevy::anti_alias::smaa::Smaa>();
        }
    }
}

/// The look of the game camera: ambient light from the sky above and the ground below (an
/// environment map, so faces turned away from the sun still show their colour, bluish from the
/// sky on top and dimmer, warmer underneath), the tonemapper, a colour grade and a light vignette.
fn grade_camera(add: On<Add<crate::player::FpsCamera>>, mut images: ResMut<Assets<Image>>, mut commands: Commands) {
    use bevy::core_pipeline::tonemapping::Tonemapping;
    use bevy::render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection};
    let sky = images.add(sky_light());
    commands.entity(add.entity).insert((
        bevy::light::EnvironmentMapLight { diffuse_map: sky.clone(), specular_map: sky, intensity: look().ambient_strength, ..default() },
        Tonemapping::TonyMcMapface,
        ColorGrading {
            global: ColorGradingGlobal { post_saturation: look().saturation, ..default() },
            shadows: ColorGradingSection { contrast: look().contrast[0], saturation: look().shadow_saturation, ..default() },
            midtones: ColorGradingSection { contrast: look().contrast[1], ..default() },
            highlights: ColorGradingSection { saturation: look().highlight_saturation, ..default() },
        },
        bevy::post_process::effect_stack::Vignette { intensity: 0.22, radius: 1.0, smoothness: 3.0, ..default() },
        Msaa::Off,
    ));
}

/// The sky's light as a small cube map: sky blue overhead, pale at the horizon, the ground's
/// dull green-brown below. Smooth enough to serve as both the diffuse (irradiance) and the
/// specular map.
fn sky_light() -> Image {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};
    const N: usize = 16;
    let [zenith, horizon, ground] = look().ambient;
    let mut data = Vec::with_capacity(N * N * 6 * 4);
    for face in 0..6 {
        for row in 0..N {
            for col in 0..N {
                let u = (col as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                let v = (row as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                // Cube faces in the usual order (+X, -X, +Y, -Y, +Z, -Z); only "up" matters.
                let dir = match face {
                    0 => Vec3::new(1.0, -v, -u),
                    1 => Vec3::new(-1.0, -v, u),
                    2 => Vec3::new(u, 1.0, v),
                    3 => Vec3::new(u, -1.0, -v),
                    4 => Vec3::new(u, -v, 1.0),
                    _ => Vec3::new(-u, -v, -1.0),
                };
                let y = dir.normalize().y;
                let c = if y >= 0.0 { horizon.lerp(zenith, y.sqrt()) } else { horizon.lerp(ground, (-y).sqrt()) };
                let c = Color::srgb(c.x, c.y, c.z).to_srgba().to_u8_array();
                data.extend_from_slice(&c);
            }
        }
    }
    let mut image = Image::new(
        Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    image
}

/// How far from the camera the sun's shadows reach.
const SHADOW_DISTANCE: f32 = 160.0;

fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut block_materials: ResMut<Assets<BlockMaterial>>,
    mut ground_materials: ResMut<Assets<crate::ground::GroundMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    // Most of the ambient light comes from the sky / ground environment map on the camera
    // (`grade_camera`); this is a little even fill on top, so nothing goes black.
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.75, 0.82, 1.0), brightness: 150.0, ..default() });
    commands.spawn((
        // A warm afternoon sun (against the cool sky fill, so lit and shaded sides differ in
        // colour as well as brightness).
        DirectionalLight {
            color: look().sun_color,
            illuminance: look().sunlight,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_translation(look().sun).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: SHADOW_DISTANCE, ..default() }.build(),
    ));

    // The terrain: a faceted low-poly mesh from the same height grid the simulation uses.
    let ground = ground_materials.add(crate::ground::ground_material(&mut images));
    commands.spawn((Name::new("Terrain"), Mesh3d(meshes.add(terrain_mesh())), MeshMaterial3d(ground)));

    // (Rivers, lakes and the sea: see `water.rs`.)

    let palette: Vec<_> = palette().into_iter().map(|m| block_materials.add(m)).collect();
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let pile = materials.add(StandardMaterial { base_color: Color::srgb(0.42, 0.40, 0.37), perceptual_roughness: 1.0, ..default() });
    commands.insert_resource(RubbleAssets { cube: cube.clone(), palette: palette.clone(), pile });
    // A thin glowing band just below the top of the big structures (bunkers, walls, the tower), so
    // they aren't featureless slabs and read as sci-fi from a distance. Cosmetic only.
    // One material per control point, for what's nearest to it: they turn to its owner's colour
    // (`conquest::light_up`), and so do the lamps and the lights indoors.
    let per_point = |materials: &mut Assets<StandardMaterial>, m: StandardMaterial| -> [Handle<StandardMaterial>; shared::conquest::POINT_COUNT] {
        core::array::from_fn(|_| materials.add(m.clone()))
    };
    let trim = per_point(&mut materials, crate::conquest::trim_material(None));
    // Lights inside roofed buildings (their walls and roofs shut out the sun): soft and cool, no
    // shadows (cheap). Houses one per floor; big sheds two, along their length, up high.
    for st in shared::map::map().structures.iter().filter(|st| !st.ruined) {
        let ground = shared::terrain::height(st.x, st.z);
        let (w, d) = st.extent();
        let long = if w >= d { Vec3::X * w / 4.0 } else { Vec3::Z * d / 4.0 };
        let centre = Vec3::new(st.x, ground, st.z);
        let lights: Vec<(Vec3, f32)> = match st.kind {
            shared::map::StructureKind::House => (0..2).map(|floor| (centre + Vec3::Y * (1.5 + floor as f32 * 3.2), 14.0)).collect(),
            shared::map::StructureKind::Hab => vec![(centre + Vec3::Y * 1.5, 10.0)],
            shared::map::StructureKind::Depot => vec![(centre + long + Vec3::Y * 3.0, 16.0), (centre - long + Vec3::Y * 3.0, 16.0)],
            shared::map::StructureKind::Hangar => vec![(centre + long + Vec3::Y * 4.0, 18.0), (centre - long + Vec3::Y * 4.0, 18.0)],
            _ => vec![],
        };
        for (at, range) in lights {
            commands.spawn((
                crate::conquest::LitBy(crate::conquest::nearest_point(at)),
                PointLight {
                    color: crate::conquest::INDOORS,
                    intensity: 120_000.0 * (range / 14.0) * (range / 14.0),
                    range,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(at),
            ));
        }
    }
    // The blocks and their dressing (caps on wall tops, rebar, masts, rubble: `dressing.rs`),
    // merged into a mesh per look per square of the map (`chunks.rs`).
    let plain = |c: Color| StandardMaterial { base_color: c, perceptual_roughness: 0.9, ..default() };
    let earth_cap = materials.add(plain(Color::srgb(0.46, 0.42, 0.36)));
    let concrete_cap = materials.add(plain(Color::srgb(0.58, 0.58, 0.56)));
    let rebar = materials.add(plain(Color::srgb(0.42, 0.24, 0.14)));
    let mast = materials.add(StandardMaterial { base_color: Color::srgb(0.25, 0.27, 0.3), metallic: 0.6, perceptual_roughness: 0.5, ..default() });
    let lamp = materials.add(StandardMaterial { base_color: Color::srgb(1.0, 0.2, 0.15), emissive: LinearRgba::rgb(6.0, 0.6, 0.4), ..default() });
    let frame = materials.add(StandardMaterial { base_color: Color::srgb(0.30, 0.32, 0.35), metallic: 0.4, perceptual_roughness: 0.6, ..default() });
    let detail = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.75, ..default() });
    let light = per_point(&mut materials, crate::conquest::lamp_material(None));
    commands.insert_resource(crate::conquest::PointLights { trim: trim.clone(), lamps: light.clone() });
    // Boulders and rubble are coloured per facet in the mesh.
    let rock = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() });
    let mut level = LevelChunks::default();
    for chunk in crate::chunks::chunks(crate::chunks::parts(shared::movement::level_blocks())) {
        use crate::chunks::Look;
        let Some(mesh) = chunk.mesh(&level::NO_RUBBLE) else {
            continue;
        };
        let mut e = commands.spawn((Mesh3d(meshes.add(mesh)), Transform::IDENTITY));
        match chunk.look {
            Look::Palette(p) => e.insert(MeshMaterial3d(palette[p as usize % palette.len()].clone())),
            Look::Trim => e.insert(MeshMaterial3d(trim[crate::conquest::nearest_point(chunk.centre())].clone())),
            Look::Rock | Look::Plant => e.insert(MeshMaterial3d(rock.clone())),
            Look::EarthCap => e.insert(MeshMaterial3d(earth_cap.clone())),
            Look::ConcreteCap => e.insert(MeshMaterial3d(concrete_cap.clone())),
            Look::Rebar => e.insert(MeshMaterial3d(rebar.clone())),
            Look::Mast => e.insert(MeshMaterial3d(mast.clone())),
            Look::Lamp => e.insert(MeshMaterial3d(lamp.clone())),
            Look::Frame => e.insert(MeshMaterial3d(frame.clone())),
            Look::Detail => e.insert(MeshMaterial3d(detail.clone())),
            Look::Light => e.insert(MeshMaterial3d(light[crate::conquest::nearest_point(chunk.centre())].clone())),
        };
        if !chunk.look.casts_shadows() {
            e.insert(bevy::light::NotShadowCaster);
        }
        let entity = e.id();
        for b in chunk.blocks() {
            let of = level.of_block.entry(b).or_default();
            if of.last() != Some(&level.chunks.len()) {
                of.push(level.chunks.len());
            }
        }
        level.chunks.push((entity, chunk));
    }
    commands.insert_resource(level);
}

/// The merged meshes drawing the level's blocks (`chunks.rs`), and which of them each block is
/// in: those are rebuilt when it's destroyed or comes back.
#[derive(Resource, Default)]
struct LevelChunks {
    chunks: Vec<(Entity, crate::chunks::Chunk)>,
    of_block: bevy::platform::collections::HashMap<usize, Vec<usize>>,
}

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
    palette: Vec<Handle<BlockMaterial>>,
    pile: Handle<StandardMaterial>,
}

/// Hide blocks that have been blown up, and throw some debris about; bring them all back for a
/// new round.
fn show_rubble(
    rubble: Query<&level::Rubble, Changed<level::Rubble>>,
    level: Res<LevelChunks>,
    mut meshes: ResMut<Assets<Mesh>>,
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
    // Build again the chunks that have lost a block, or (a new round) got one back.
    let mut stale: Vec<usize> = (0..blocks.len())
        .filter(|i| rubble.is_destroyed(*i) != seen.is_destroyed(*i))
        .filter_map(|i| level.of_block.get(&i))
        .flatten()
        .copied()
        .collect();
    stale.sort_unstable();
    stale.dedup();
    for (entity, chunk) in stale.into_iter().map(|i| &level.chunks[i]) {
        match chunk.mesh(rubble) {
            Some(mesh) => commands.entity(*entity).insert((Mesh3d(meshes.add(mesh)), Visibility::Inherited)),
            None => commands.entity(*entity).insert(Visibility::Hidden),
        };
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

/// Fog component for the camera, matched to the sky's horizon, warmer looking towards the sun.
/// Thickening with the square of the distance: clear close up, about half gone at 300 m, never
/// quite total (so the nearest mountains still show through it).
pub fn fog() -> DistanceFog {
    DistanceFog {
        color: look().horizon,
        directional_light_color: look().sun_fog,
        directional_light_exponent: 10.0,
        falloff: FogFalloff::from_visibility_squared(1100.0),
    }
}

/// A flat-shaded (every triangle its own vertices) mesh of the terrain grid, coloured by height
/// and steepness: sandy hollows, grassy slopes, rocky peaks and banks.
/// The terrain. Its normals are partway between flat facets and smooth slopes: the low-poly shapes
/// still read, but flat ground isn't a checkerboard. (Rock, roads and worn earth are painted by the
/// material, `ground.rs`.)
fn terrain_mesh() -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    let g = shared::terrain::grid();
    let last = g.n - 1;
    let p = |ix: usize, iz: usize| Vec3::new(g.origin + ix as f32 * g.cell, g.at(ix, iz), g.origin + iz as f32 * g.cell);
    let smooth = |ix: usize, iz: usize| {
        let (x0, x1, z0, z1) = (p(ix.saturating_sub(1), iz), p((ix + 1).min(last), iz), p(ix, iz.saturating_sub(1)), p(ix, (iz + 1).min(last)));
        (z1 - z0).cross(x1 - x0).normalize()
    };
    let mut positions = Vec::with_capacity(last * last * 6);
    let mut normals = Vec::with_capacity(last * last * 6);
    let mut colors = Vec::with_capacity(last * last * 6);
    for ix in 0..last {
        for iz in 0..last {
            let (a, b, c, d) = ((ix, iz), (ix + 1, iz), (ix, iz + 1), (ix + 1, iz + 1));
            for tri in [[a, c, b], [b, c, d]] {
                let [q0, q1, q2] = tri.map(|(x, z)| p(x, z));
                let flat = (q1 - q0).cross(q2 - q0).normalize();
                let centre = (q0 + q1 + q2) / 3.0;
                // A little per-triangle variation, so the low-poly facets read.
                let jitter = (((centre.x * 12.9898 + centre.z * 78.233).sin() * 43758.547).fract() - 0.5) * look().facets;
                for (x, z) in tri {
                    let v = p(x, z);
                    positions.push(v.to_array());
                    normals.push(smooth(x, z).lerp(flat, look().flatness).normalize().to_array());
                    colors.push(ground_color(v.y, 1.0, jitter));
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

/// The ground's colour from its height and slope alone (`up`: its normal's y), linear.
pub fn ground_color(height: f32, up: f32, jitter: f32) -> [f32; 4] {
    let &crate::look::Look { sand, grass, high_grass, rock, .. } = look();
    // Rock in layers: warm and cool strata a few metres thick, the way low-poly cliffs are drawn.
    let strata = ((height / 3.4 + jitter * 1.5).rem_euclid(1.0) < 0.5) as u8 as f32;
    let rock = rock[0].lerp(rock[1], strata);
    let base = if height < -9.0 {
        sand.lerp(grass, ((height + 12.0) / 3.0).clamp(0.0, 1.0))
    } else {
        grass.lerp(high_grass, ((height - 2.0) / 12.0).clamp(0.0, 1.0))
    };
    // Steep ground is bare rock: from ~42 degrees, fully rock by ~55 (so the 45-degree rise at the
    // edge of the map is grass broken by rock, not a grey wall).
    let c = base.lerp(rock, ((0.74 - up) / 0.16).clamp(0.0, 1.0)) + Vec3::splat(jitter);
    let c = Color::srgb(c.x, c.y, c.z).to_linear();
    [c.red, c.green, c.blue, 1.0]
}

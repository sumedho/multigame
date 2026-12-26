//! Compile the GPU pipelines up front. On macOS and in the browser, Bevy compiles a pipeline the
//! first time something needs it, and the frame waits; with a cold shader cache that can take a
//! few hundred milliseconds. Things you only see now and then (an explosion, a rocket's smoke,
//! the damage vignette, the crosshair arcs) would otherwise hitch the first time they appear,
//! mid-fight.
//!
//! So whenever a material is added (most at startup; the models' as they load), a speck of it sits
//! in front of the camera for a few frames (too small to see), and the HUD's gradient drawing is
//! used once at startup, invisibly. `scripts/bench.sh` reports any pipeline still compiled after
//! loading ("late pipelines").

use crate::player::FpsCamera;
use bevy::prelude::*;
use bevy::ui::{AngularColorStop, ColorStop, ConicGradient, RadialGradient, RadialGradientShape, UiPosition};

pub struct WarmupPlugin;

impl Plugin for WarmupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, init_cube).add_systems(PostStartup, warm_gradients).add_systems(
            Update,
            (
                (
                    warm::<StandardMaterial>,
                    warm::<crate::water::WaterMaterial>,
                    warm::<crate::model_material::ModelMaterial>,
                    warm::<crate::ground::GroundMaterial>,
                    warm::<crate::explosions::PuffMaterial>,
                    warm::<crate::storm::RainMaterial>,
                    warm_decals,
                    warm_facets,
                ),
                clear_specks,
            )
                .chain(),
        );
    }
}

/// Frames to keep the specks up (pipelines are queued on the first, compiled within a few).
const FRAMES: u32 = 8;

/// Frames left before it goes.
#[derive(Component)]
struct Speck(u32);

/// The unit cube the specks are made of.
#[derive(Resource)]
struct SpeckCube(Handle<Mesh>);

/// The same, laid out like the models' meshes.
#[derive(Resource)]
struct ModelSpeckCube(Handle<Mesh>);

fn init_cube(mut meshes: ResMut<Assets<Mesh>>, mut commands: Commands) {
    commands.insert_resource(SpeckCube(meshes.add(Cuboid::new(1.0, 1.0, 1.0))));
    // The models' meshes have vertex colours and no UVs, which makes for different pipelines.
    let mut model = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
    model.remove_attribute(Mesh::ATTRIBUTE_UV_0);
    model.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; model.count_vertices()]);
    commands.insert_resource(ModelSpeckCube(meshes.add(model)));
}

/// A tiny cube of each new material of type `M`, just in front of the camera.
fn warm<M: Material>(
    mut events: MessageReader<AssetEvent<M>>,
    camera: Query<Entity, With<FpsCamera>>,
    cube: Option<Res<SpeckCube>>,
    model_cube: Option<Res<ModelSpeckCube>>,
    mut assets: ResMut<Assets<M>>,
    mut commands: Commands,
) {
    let added: Vec<_> = events.read().filter_map(|e| if let AssetEvent::Added { id } = e { Some(*id) } else { None }).collect();
    let (Ok(camera), Some(cube), Some(model_cube)) = (camera.single(), cube, model_cube) else {
        return;
    };
    // Models are drawn with their own material, and their glowing parts with the standard one.
    let is = |other| core::any::TypeId::of::<M>() == other;
    let on_models = is(core::any::TypeId::of::<crate::model_material::ModelMaterial>());
    let on_both = is(core::any::TypeId::of::<StandardMaterial>());
    let speck = |i: usize| Transform::from_xyz((i % 16) as f32 * 0.001, (i / 16) as f32 * 0.001, -0.5).with_scale(Vec3::splat(0.0005));
    let mut i = 0;
    for handle in added.into_iter().filter_map(|id| assets.get_strong_handle(id)) {
        if on_models || on_both {
            commands.spawn((Speck(FRAMES), ChildOf(camera), Mesh3d(model_cube.0.clone()), MeshMaterial3d(handle.clone()), speck(i)));
        }
        if !on_models {
            commands.spawn((Speck(FRAMES), ChildOf(camera), Mesh3d(cube.0.clone()), MeshMaterial3d(handle), speck(i)));
        }
        i += 1;
    }
    if i > 0 {
        debug!("Warming up the pipelines for {i} new {}", core::any::type_name::<M>());
    }
}

/// Decals are drawn on their own quad (with tangents), so warm them up on that.
fn warm_decals(
    mut events: MessageReader<AssetEvent<crate::effects::DecalMaterial>>,
    camera: Query<Entity, With<FpsCamera>>,
    mut assets: ResMut<Assets<crate::effects::DecalMaterial>>,
    mut commands: Commands,
) {
    let added: Vec<_> = events.read().filter_map(|e| if let AssetEvent::Added { id } = e { Some(*id) } else { None }).collect();
    let Ok(camera) = camera.single() else {
        return;
    };
    for handle in added.into_iter().filter_map(|id| assets.get_strong_handle(id)) {
        commands.spawn((
            Speck(FRAMES),
            ChildOf(camera),
            bevy::pbr::decal::ForwardDecal,
            MeshMaterial3d(handle),
            Transform::from_xyz(0.0, 0.0, -0.5).with_scale(Vec3::splat(0.0005)),
        ));
    }
}

/// The glowing shapes (`clouds::Facets`: beams, shockwaves, shields) have their own mesh layout,
/// drawn with unlit materials.
fn warm_facets(
    mut events: MessageReader<AssetEvent<StandardMaterial>>,
    camera: Query<Entity, With<FpsCamera>>,
    mut speck: Local<Option<Handle<Mesh>>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut assets: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let added: Vec<_> = events.read().filter_map(|e| if let AssetEvent::Added { id } = e { Some(*id) } else { None }).collect();
    let Ok(camera) = camera.single() else {
        return;
    };
    for id in added {
        if !assets.get(id).is_some_and(|m| m.unlit) {
            continue;
        }
        let Some(handle) = assets.get_strong_handle(id) else {
            continue;
        };
        let mesh = speck.get_or_insert_with(|| {
            let mut facet = crate::clouds::Facets::default();
            facet.tri([Vec3::NEG_X, Vec3::X, Vec3::Y], LinearRgba::WHITE);
            meshes.add(facet.mesh())
        });
        commands.spawn((
            Speck(FRAMES),
            ChildOf(camera),
            Mesh3d(mesh.clone()),
            MeshMaterial3d(handle),
            Transform::from_xyz(0.0, 0.001, -0.5).with_scale(Vec3::splat(0.0005)),
        ));
    }
}

/// The HUD draws gradients (the damage vignette, the crosshair arcs) only now and then: use the
/// pipeline once at startup, invisibly.
fn warm_gradients(mut commands: Commands) {
    let clear = Color::NONE;
    commands.spawn((
        Speck(FRAMES),
        Node { position_type: PositionType::Absolute, width: px(4), height: px(4), border: UiRect::all(px(1)), border_radius: BorderRadius::MAX, ..default() },
        BackgroundGradient(vec![
            RadialGradient::new(UiPosition::CENTER, RadialGradientShape::FarthestCorner, vec![ColorStop::percent(clear, 0), ColorStop::percent(clear, 100)])
                .into(),
        ]),
        BorderGradient(vec![
            ConicGradient::new(UiPosition::CENTER, vec![AngularColorStop::new(clear, 0.0), AngularColorStop::new(clear, 1.0)]).into(),
        ]),
    ));
}

fn clear_specks(mut specks: Query<(Entity, &mut Speck)>, mut commands: Commands) {
    for (e, mut speck) in &mut specks {
        speck.0 = speck.0.saturating_sub(1);
        if speck.0 == 0 {
            commands.entity(e).despawn();
        }
    }
}

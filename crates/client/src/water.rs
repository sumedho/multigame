//! Rivers, lakes and the sea: the continuous sheet from `shared::terrain::water_surface`, drawn
//! with a custom material (the standard PBR material extended by `water.wesl`):
//!
//! - **Waves** on the GPU: the vertex shader bobs each vertex by its own amount (none at the
//!   shore), so the facets tilt and the sun glints off them.
//! - **Faceted**: each triangle is lit with its own flat normal (from screen-space derivatives).
//! - **Colour by thickness**: how much water there is between the surface and whatever's under
//!   it, from the camera's depth prepass: turquoise where it's thin, deep blue where it's thick, and
//!   a foam line wherever it meets something (the banks, rocks, bridge posts). Without a depth
//!   prepass it falls back on the depth baked into the mesh.
//!
//! On a map with a sea, the open ocean carries on past the edge of the map to the horizon
//! ([`ocean_surface`]), in the same material.
//!
//! Cosmetic only: swimming and shots use `shared::terrain`'s water level.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "water.wesl");
        app.add_plugins(MaterialPlugin::<WaterMaterial>::default()).add_systems(Startup, spawn_water);
    }
}

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, Water>;

/// The water's own settings (the shader's `WaterSettings`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct Water {
    #[uniform(100)]
    settings: WaterSettings,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
struct WaterSettings {
    /// Linear colours (alpha is opacity).
    shallow: Vec4,
    deep: Vec4,
    foam: Vec4,
    /// x: thickness (m) at which it's fully deep; y: foam width (m); z: wave speed; w: 1 to colour
    /// it by no more than its real depth.
    params: Vec4,
}

impl MaterialExtension for Water {
    fn vertex_shader() -> ShaderRef {
        "embedded://client/water.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://client/water.wesl".into()
    }
}

fn linear([r, g, b, a]: [f32; 4]) -> Vec4 {
    Vec4::from_array(LinearRgba::from(Color::srgba(r, g, b, a)).to_f32_array())
}

/// The water mesh: positions at rest, an up normal (the shader works out the real ones), and in
/// the UVs the depth of water at each vertex and how far it bobs.
pub fn water_mesh(surface: &[shared::terrain::WaterVertex]) -> Mesh {
    let count = surface.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, surface.iter().map(|v| v.pos.to_array()).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; surface.len()])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, surface.iter().map(|v| [v.depth, v.wave]).collect::<Vec<_>>())
        .with_inserted_indices(Indices::U32((0..count).collect()))
}

/// The open sea beyond the map's edge, out to `OCEAN_REACH`: squares growing outwards from the
/// edge, each side cut where the map's own water has vertices (every grid cell) so the two meet
/// without cracks when the waves move them.
fn ocean_surface(sea: f32) -> Vec<shared::terrain::WaterVertex> {
    const OCEAN_REACH: f32 = 4000.0;
    let g = shared::terrain::grid();
    let half = -g.origin;
    let segments = g.n - 1;
    let vertex = |r: f32, side: usize, t: f32| {
        let along = -r + 2.0 * r * t;
        let (x, z) = match side {
            0 => (along, -r),
            1 => (r, along),
            2 => (-along, r),
            _ => (-r, -along),
        };
        shared::terrain::WaterVertex { pos: Vec3::new(x, sea, z), depth: 50.0, wave: shared::terrain::WAVE_HEIGHT }
    };
    let mut radii = vec![half];
    while *radii.last().unwrap() < OCEAN_REACH {
        let r = *radii.last().unwrap();
        radii.push(r + (r * 0.25).max(20.0));
    }
    let mut out = Vec::new();
    for w in radii.windows(2) {
        let (r0, r1) = (w[0], w[1]);
        for side in 0..4 {
            for j in 0..segments {
                let (t0, t1) = (j as f32 / segments as f32, (j + 1) as f32 / segments as f32);
                let (a, b) = (vertex(r0, side, t0), vertex(r0, side, t1));
                let (c, d) = (vertex(r1, side, t0), vertex(r1, side, t1));
                out.extend([a, c, b, b, c, d]);
            }
        }
    }
    out
}

fn spawn_water(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<WaterMaterial>>) {
    let mut surface = shared::terrain::water_surface(shared::terrain::grid());
    if let Some(sea) = shared::map::map().terrain.sea_level {
        surface.extend(ocean_surface(sea));
    }
    if surface.is_empty() {
        return;
    }
    let material = materials.add(ExtendedMaterial {
        base: StandardMaterial {
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.2,
            reflectance: 0.3,
            ..default()
        },
        extension: Water {
            settings: WaterSettings {
                shallow: linear(crate::look::look().water[0]),
                deep: linear(crate::look::look().water[1]),
                foam: linear([0.85, 0.95, 0.97, 0.9]),
                params: Vec4::new(crate::look::look().water_depth, 0.25, if crate::look::look().storm { 1.5 } else { 1.0 }, crate::look::look().clear_water as u8 as f32),
            },
        },
    });
    commands.spawn((
        Name::new("Water"),
        Mesh3d(meshes.add(water_mesh(&surface))),
        MeshMaterial3d(material),
        bevy::light::NotShadowCaster,
    ));
}

//! The models' material (vehicles, guns, soldiers): the standard one, extended by `model.wesl`
//! with detail worked out per pixel in the mesh's own space (so it moves with the model): panel
//! seams, a slight mottling of colour and sheen, and a rim of sky light round the silhouette so
//! models stand out against the ground. `models.rs` swaps it in for the glTF's own materials as
//! models spawn. Cosmetic only.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

pub struct ModelMaterialPlugin;

impl Plugin for ModelMaterialPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "model.wesl");
        app.add_plugins(MaterialPlugin::<ModelMaterial>::default());
    }
}

pub type ModelMaterial = ExtendedMaterial<StandardMaterial, ModelDetail>;

/// Bindless, like the standard material it extends: models' draws batch together, as they did
/// with their plain glTF materials. (Without it they cost a millisecond and a half a frame.) The
/// shader reads the data from an array in bindless mode and a uniform otherwise (the browser).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[data(50, ModelSettings, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct ModelDetail {
    /// x: panel size (m; 0 = no seams); y: rim light strength; z: mottling; w: unused.
    detail: Vec4,
    /// rgb: the team's colour (linear), painted in broad stripes; w: how solidly (0 = none).
    paint: Vec4,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct ModelSettings {
    detail: Vec4,
    paint: Vec4,
}

impl From<&ModelDetail> for ModelSettings {
    fn from(d: &ModelDetail) -> Self {
        ModelSettings { detail: d.detail, paint: d.paint }
    }
}

impl MaterialExtension for ModelDetail {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/model.wesl".into()
    }
}

/// How a model's surfaces are detailed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// Seams every this many metres (0 = none).
    pub panels: f32,
    pub rim: f32,
    pub mottle: f32,
}

impl Detail {
    pub const VEHICLE: Detail = Detail { panels: 0.7, rim: 0.3, mottle: 0.1 };
    pub const GUN: Detail = Detail { panels: 0.16, rim: 0.2, mottle: 0.08 };
    pub const SOLDIER: Detail = Detail { panels: 0.0, rim: 0.35, mottle: 0.06 };
    /// Team colours: a clean coat, with the rim.
    pub const PAINT: Detail = Detail { panels: 0.0, rim: 0.3, mottle: 0.0 };
    /// Light lines: just as they are.
    pub const GLOW: Detail = Detail { panels: 0.0, rim: 0.0, mottle: 0.0 };

    /// A key for caching materials made with it.
    pub fn key(self) -> [u32; 3] {
        [self.panels.to_bits(), self.rim.to_bits(), self.mottle.to_bits()]
    }
}

pub fn model_material(base: StandardMaterial, detail: Detail) -> ModelMaterial {
    painted(base, detail, None)
}

/// The same, with stripes of a team's colour.
pub fn painted(base: StandardMaterial, detail: Detail, paint: Option<Color>) -> ModelMaterial {
    ExtendedMaterial {
        base,
        extension: ModelDetail { detail: Vec4::new(detail.panels, detail.rim, detail.mottle, 0.0), paint: paint.map_or(Vec4::ZERO, |c| c.to_linear().to_vec3().extend(0.85)) },
    }
}

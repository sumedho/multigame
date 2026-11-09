//! The level's blocks' material: the standard one, extended by `block.wesl` with surface detail
//! (worn edges, grime at the bottom, panel seams / bands / rock patches by style), all worked out
//! per pixel so the blocks can keep sharing one cube mesh. Cosmetic only.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

pub struct BlockMaterialPlugin;

impl Plugin for BlockMaterialPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "block.wesl");
        app.add_plugins(MaterialPlugin::<BlockMaterial>::default());
    }
}

pub type BlockMaterial = ExtendedMaterial<StandardMaterial, BlockDetail>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct BlockDetail {
    #[uniform(100)]
    settings: BlockSettings,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
struct BlockSettings {
    /// x: style; y: panel / band size (m); z: edge wear; w: grime.
    style: Vec4,
    /// rgb: seam / alternate band colour multiplier; w: mottling strength.
    accent: Vec4,
}

impl MaterialExtension for BlockDetail {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/block.wesl".into()
    }
}

/// How a block's surface is drawn (the shader's styles).
#[derive(Clone, Copy)]
pub enum Style {
    Plain,
    /// Seams every this many metres both ways.
    Panels(f32),
    /// Horizontal courses this many metres high.
    Bands(f32),
    Rock,
    /// Rows of bags this many metres high.
    Bags(f32),
    /// Vertical ribs (corrugated metal) this many metres apart, on the sides.
    Ribs(f32),
}

/// A material for blocks of `color`, drawn in `style`, with `wear` on the edges and `grime` at the
/// bottom (both 0..1); `accent` multiplies the colour on seams / alternate bands.
pub fn block_material(color: Color, style: Style, wear: f32, grime: f32, accent: Vec3) -> BlockMaterial {
    let (id, size) = match style {
        Style::Plain => (0.0, 0.0),
        Style::Panels(s) => (1.0, s),
        Style::Bands(s) => (2.0, s),
        Style::Rock => (3.0, 0.0),
        Style::Bags(s) => (4.0, s),
        Style::Ribs(s) => (5.0, s),
    };
    ExtendedMaterial {
        base: StandardMaterial { base_color: color, perceptual_roughness: 0.9, ..default() },
        extension: BlockDetail {
            settings: BlockSettings { style: Vec4::new(id, size, wear, grime), accent: accent.extend(0.16) },
        },
    }
}

//! The level's blocks (and what dresses them) merged into a few big meshes: one per look per
//! `CELL`-sized square of the map, instead of an entity per block. Thousands of separate block
//! entities were most of a frame (visibility, batching and the shadow passes all walk them).
//! Cosmetic only.
//!
//! A chunk remembers its parts, so when a block is destroyed (or a new round brings them back)
//! the chunks holding its parts are simply built again without it (`world::show_rubble`).
//!
//! Every box keeps its own 0..1 UVs per face and its real world positions, which is all
//! `block.wesl` needs to work out seams, worn edges and grime.

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use shared::level::{self, Block, Rubble};

use crate::dressing::{self, DressingKind};

/// The side of a chunk's square of the map (m): small enough that what's behind the camera or
/// beyond the shadows' reach is still culled, big enough that there are few of them.
pub const CELL: f32 = 64.0;

/// Which material a part is drawn with: parts are merged per look.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Look {
    /// A block, by `Block::palette`.
    Palette(u8),
    /// The glowing band near the top of big structures.
    Trim,
    /// Boulders, rubble and trees: coloured per facet in the mesh.
    Rock,
    /// Undergrowth: the same, but too low to be worth a shadow.
    Plant,
    EarthCap,
    ConcreteCap,
    Rebar,
    Mast,
    Lamp,
    Frame,
    /// The buildings' modelled details (`details.rs`): coloured by vertex.
    Detail,
    /// Their lamps and light fittings.
    Light,
}

impl Look {
    /// Thin things whose shadows aren't worth drawing.
    pub fn casts_shadows(self) -> bool {
        !matches!(self, Look::Plant | Look::Rebar | Look::Mast | Look::Lamp | Look::Frame | Look::Detail | Look::Light)
    }
}

#[derive(Clone, Copy)]
enum Shape {
    /// A unit cube, sized and placed by the part's transform.
    Cube,
    /// `dressing::rock_mesh(half, seed)`.
    Rock { half: Vec3, seed: u32 },
    /// `plants.rs`: a piece of trunk, a tree's crown, a clump of undergrowth.
    Trunk { half: Vec3, seed: u32 },
    Crown { seed: u32 },
    Plant { seed: u32 },
}

/// One box or boulder.
#[derive(Clone, Copy)]
pub struct Part {
    /// The block it goes with (`None`: nothing can destroy it).
    block: Option<usize>,
    look: Look,
    shape: Shape,
    transform: Transform,
    /// The colour of a `Look::Detail`.
    color: Option<Color>,
}

/// Everything drawn for the level's blocks: the boxes themselves (boulders for rock), the glowing
/// trim on big structures, and the dressing (caps, rebar, masts, frames, rubble).
pub fn parts(blocks: &[Block]) -> Vec<Part> {
    let mut out = Vec::new();
    for d in dressing::dressing(blocks) {
        let (look, shape) = match d.kind {
            DressingKind::EarthCap => (Look::EarthCap, Shape::Cube),
            DressingKind::ConcreteCap => (Look::ConcreteCap, Shape::Cube),
            DressingKind::Rebar => (Look::Rebar, Shape::Cube),
            DressingKind::Mast => (Look::Mast, Shape::Cube),
            DressingKind::Lamp => (Look::Lamp, Shape::Cube),
            DressingKind::Frame => (Look::Frame, Shape::Cube),
            DressingKind::Rubble => (Look::Rock, Shape::Rock { half: Vec3::splat(0.5), seed: 7 }),
        };
        out.push(Part { block: d.block, look, shape, transform: d.transform, color: None });
    }
    for d in crate::details::details(blocks, &level::openings()) {
        out.push(Part {
            block: Some(d.block),
            look: if d.color.is_some() { Look::Detail } else { Look::Light },
            shape: Shape::Cube,
            transform: Transform::from_translation(d.center).with_scale(d.size),
            color: d.color,
        });
    }
    for (at, size, seed) in crate::plants::undergrowth(blocks) {
        let transform = Transform::from_translation(at).with_scale(Vec3::splat(size));
        out.push(Part { block: None, look: Look::Plant, shape: Shape::Plant { seed }, transform, color: None });
    }
    for (i, block) in blocks.iter().enumerate() {
        if block.palette == level::PALETTE_TRUNK {
            // The same for every piece of one tree, so they join up.
            let seed = (block.center.x * 31.0 + block.center.z * 7.0).abs() as u32;
            let mut piece = |shape, at| out.push(Part { block: Some(i), look: Look::Rock, shape, transform: Transform::from_translation(at), color: None });
            piece(Shape::Trunk { half: block.half_size, seed }, block.center);
            let above = |b: &Block| b.palette == block.palette && b.center.xz() == block.center.xz() && b.center.y > block.center.y + 0.1;
            if !blocks.iter().any(above) {
                piece(Shape::Crown { seed }, block.center.with_y(block.top()));
            }
            continue;
        }
        if block.palette == level::PALETTE_ROCK {
            out.push(Part {
                block: Some(i),
                look: Look::Rock,
                shape: Shape::Rock { half: block.half_size, seed: i as u32 },
                transform: Transform::from_translation(block.center),
                color: None,
            });
            continue;
        }
        out.push(Part {
            block: Some(i),
            look: Look::Palette(block.palette),
            shape: Shape::Cube,
            transform: Transform::from_translation(block.center).with_scale(block.half_size * 2.0),
            color: None,
        });
        // A thin glowing band just below the top of the big structures (bunkers, walls, the
        // tower; not a pillbox, whose walls are in odd pieces), so they aren't featureless slabs and read as sci-fi from a distance.
        let structure = matches!(block.palette, 0 | 2);
        if structure && block.half_size.y > 1.5 && block.half_size.x.max(block.half_size.z) > 1.5 {
            let top = block.center + Vec3::Y * (block.half_size.y - 0.3);
            out.push(Part {
                block: Some(i),
                look: Look::Trim,
                shape: Shape::Cube,
                transform: Transform::from_translation(top)
                    .with_scale(Vec3::new(block.half_size.x * 2.0 + 0.06, 0.14, block.half_size.z * 2.0 + 0.06)),
                color: None,
            });
        }
    }
    out
}

/// The parts with one look in one square of the map: one mesh, one entity.
pub struct Chunk {
    pub look: Look,
    parts: Vec<Part>,
}

/// Sort the parts into chunks, by look and by which `CELL` square their centre is in.
pub fn chunks(parts: Vec<Part>) -> Vec<Chunk> {
    let mut by: BTreeMap<(Look, i32, i32), Vec<Part>> = BTreeMap::new();
    for p in parts {
        let at = p.transform.translation;
        by.entry((p.look, (at.x / CELL).floor() as i32, (at.z / CELL).floor() as i32)).or_default().push(p);
    }
    by.into_iter().map(|((look, ..), parts)| Chunk { look, parts }).collect()
}

/// A mesh's vertices, read once and copied (moved into place) for each part that uses it.
struct Source {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Source {
    fn of(mesh: &Mesh) -> Self {
        let vec3s = |attribute| match mesh.attribute(attribute) {
            Some(VertexAttributeValues::Float32x3(v)) => v.iter().map(|p| Vec3::from(*p)).collect(),
            _ => Vec::new(),
        };
        Source {
            positions: vec3s(Mesh::ATTRIBUTE_POSITION),
            normals: vec3s(Mesh::ATTRIBUTE_NORMAL),
            uvs: match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
                Some(VertexAttributeValues::Float32x2(v)) => v.clone(),
                _ => Vec::new(),
            },
            colors: match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
                Some(VertexAttributeValues::Float32x4(v)) => v.clone(),
                _ => Vec::new(),
            },
            indices: mesh.indices().map(|i| i.iter().map(|i| i as u32).collect()).unwrap_or_default(),
        }
    }
}

impl Chunk {
    /// The middle of its parts.
    pub fn centre(&self) -> Vec3 {
        self.parts.iter().map(|p| p.transform.translation).sum::<Vec3>() / self.parts.len().max(1) as f32
    }

    /// The blocks whose destruction changes this chunk.
    pub fn blocks(&self) -> impl Iterator<Item = usize> + '_ {
        self.parts.iter().filter_map(|p| p.block)
    }

    /// The chunk's mesh with the parts of destroyed blocks left out (`None`: nothing's left).
    pub fn mesh(&self, rubble: &Rubble) -> Option<Mesh> {
        let cube = Source::of(&Cuboid::new(1.0, 1.0, 1.0).mesh().build());
        let (mut positions, mut normals, mut uvs, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for part in self.parts.iter().filter(|p| p.block.is_none_or(|b| !rubble.is_destroyed(b))) {
            let own = match part.shape {
                Shape::Cube => None,
                Shape::Rock { half, seed } => Some(dressing::rock_mesh(half, seed)),
                Shape::Trunk { half, seed } => Some(crate::plants::trunk_mesh(crate::look::look().flora, half, seed)),
                Shape::Crown { seed } => Some(crate::plants::crown_mesh(crate::look::look().flora, seed)),
                Shape::Plant { seed } => Some(crate::plants::plant_mesh(crate::look::look().flora, seed)),
            }
            .map(|mesh| Source::of(&mesh));
            let source = own.as_ref().unwrap_or(&cube);
            let t = part.transform;
            let first = positions.len() as u32;
            positions.extend(source.positions.iter().map(|p| t.transform_point(*p).to_array()));
            // (Dividing by the scale keeps normals square to a stretched face.)
            normals.extend(source.normals.iter().map(|n| (t.rotation * (*n / t.scale)).normalize_or_zero().to_array()));
            match part.color {
                // (No UVs: laid out like the models' meshes, whose pipelines are warm.)
                Some(color) => colors.resize(positions.len(), color.to_linear().to_f32_array()),
                None => {
                    uvs.extend_from_slice(&source.uvs);
                    colors.extend_from_slice(&source.colors);
                }
            }
            indices.extend(source.indices.iter().map(|i| first + i));
        }
        if positions.is_empty() {
            return None;
        }
        let count = positions.len();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_indices(Indices::U32(indices));
        // A chunk's parts all have the same look, so the same shape: boxes have UVs, boulders
        // and details colours.
        if uvs.len() == count {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        }
        if colors.len() == count {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        }
        Some(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positions(mesh: &Mesh) -> Vec<Vec3> {
        Source::of(mesh).positions
    }

    #[test]
    fn every_block_is_drawn_where_it_stands() {
        let blocks = shared::movement::level_blocks();
        let chunks = chunks(parts(blocks));
        // Far fewer things to draw than blocks.
        assert!(chunks.len() * 5 < blocks.len(), "{} chunks for {} blocks", chunks.len(), blocks.len());
        let mut drawn = vec![false; blocks.len()];
        for chunk in &chunks {
            let mesh = chunk.mesh(&level::NO_RUBBLE).expect("a mesh");
            let n = positions(&mesh).len();
            for attribute in [Mesh::ATTRIBUTE_NORMAL.id, Mesh::ATTRIBUTE_UV_0.id, Mesh::ATTRIBUTE_COLOR.id] {
                if let Some(values) = mesh.attribute(attribute) {
                    assert_eq!(values.len(), n, "{:?}", chunk.look);
                }
            }
            // Boxes need UVs for the block shader; boulders are coloured.
            let wanted = if matches!(chunk.look, Look::Rock | Look::Plant | Look::Detail) { Mesh::ATTRIBUTE_COLOR.id } else { Mesh::ATTRIBUTE_UV_0.id };
            assert!(mesh.attribute(wanted).is_some(), "{:?}", chunk.look);
            assert!(mesh.indices().unwrap().iter().all(|i| i < n));
            for b in chunk.blocks() {
                drawn[b] = true;
            }
        }
        assert!(drawn.iter().all(|d| *d), "a block isn't in any chunk");

        // One block alone: its box's corners, exactly.
        let i = blocks.iter().position(|b| b.palette != level::PALETTE_ROCK).unwrap();
        let alone = Chunk { look: Look::Palette(blocks[i].palette), parts: parts(blocks).into_iter().filter(|p| p.block == Some(i) && p.look != Look::Trim && matches!(p.look, Look::Palette(_))).collect() };
        let mesh = alone.mesh(&level::NO_RUBBLE).unwrap();
        let ps = positions(&mesh);
        assert_eq!(ps.len(), 24);
        let (min, max) = ps.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        assert!((min - (blocks[i].center - blocks[i].half_size)).length() < 1e-3);
        assert!((max - (blocks[i].center + blocks[i].half_size)).length() < 1e-3);
    }

    #[test]
    fn a_destroyed_block_leaves_its_chunks() {
        let blocks = shared::movement::level_blocks();
        let chunks = chunks(parts(blocks));
        let chunk = chunks.iter().find(|c| matches!(c.look, Look::Palette(_)) && c.blocks().count() > 1).unwrap();
        let whole = positions(&chunk.mesh(&level::NO_RUBBLE).unwrap()).len();
        let mut rubble = Rubble::default();
        let gone = chunk.blocks().next().unwrap();
        rubble.destroy(gone);
        let left = positions(&chunk.mesh(&rubble).unwrap()).len();
        assert_eq!(left, whole - 24 * chunk.blocks().filter(|b| *b == gone).count());
        // All of them gone: nothing to draw.
        for b in chunk.blocks() {
            rubble.destroy(b);
        }
        assert!(chunk.mesh(&rubble).is_none());
    }
}

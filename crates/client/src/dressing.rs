//! Shapes drawn over the level's blocks in place of plain boxes. Cosmetic only: collision and
//! shots still use the blocks' boxes, so everything here stays inside (or within a few centimetres
//! of) the box it dresses.
//!
//! - **Rocks**: a faceted boulder per rock block: a box's surface (3 x 3 points a face) with the
//!   corners cut well back, the edges a little, every point jittered inwards and sideways, flat
//!   shaded, and coloured per facet (moss on the tops, darker and lighter bands on the sides).

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

fn hash(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// A boulder filling (and never leaving) a box of `half` size centred on the origin. `seed`
/// varies its shape.
pub fn rock_mesh(half: Vec3, seed: u32) -> Mesh {
    // A point of the box's surface on its 3 x 3 x 3 grid (coordinates -1, 0, 1), moved.
    let point = |c: IVec3| -> Vec3 {
        let key = seed.wrapping_mul(7919) ^ ((c.x + 1) as u32 * 9 + (c.y + 1) as u32 * 3 + (c.z + 1) as u32).wrapping_mul(2_654_435_761);
        let r = |k: u32| hash(key.wrapping_add(k));
        let on_face = [c.x, c.y, c.z].iter().filter(|v| **v != 0).count();
        // Corners cut back hard, edge midpoints a little, face centres not at all.
        let pull = [0.0, 0.0, 0.16, 0.36][on_face] + r(1) * 0.12;
        let v = c.as_vec3();
        let mut p = Vec3::ZERO;
        for (axis, (out, k)) in [(v.x, 2u32), (v.y, 3), (v.z, 4)].into_iter().enumerate() {
            p[axis] = if out != 0.0 {
                out * (1.0 - pull - r(k) * 0.08)
            } else {
                // Along the face: shift a little either way.
                (r(k) - 0.5) * 0.5
            };
        }
        p * half
    };
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut colors = Vec::new();
    let rock_a = Vec3::new(0.52, 0.49, 0.45);
    let rock_b = Vec3::new(0.43, 0.42, 0.41);
    let moss = Vec3::new(0.42, 0.50, 0.31);
    let mut tri = |a: Vec3, b: Vec3, c: Vec3, k: u32| {
        let mut n = (b - a).cross(c - a).normalize_or_zero();
        let centre = (a + b + c) / 3.0;
        let (b, c) = if n.dot(centre) < 0.0 {
            n = -n;
            (c, b)
        } else {
            (b, c)
        };
        let shade = 0.85 + 0.3 * hash(seed ^ k.wrapping_mul(97));
        let side = if hash(seed.wrapping_add(k / 2)) < 0.5 { rock_a } else { rock_b };
        let base = side.lerp(moss, ((n.y - 0.55) / 0.3).clamp(0.0, 1.0) * 0.8);
        let col = Color::srgb(base.x * shade, base.y * shade, base.z * shade).to_linear().to_f32_array();
        for v in [a, b, c] {
            positions.push(v.to_array());
            normals.push(n.to_array());
            colors.push(col);
        }
    };
    // Each face of the box as 2 x 2 quads, split along a random diagonal.
    let mut k = 0u32;
    for axis in 0..3 {
        for side in [-1, 1] {
            let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
            for i in -1..1 {
                for j in -1..1 {
                    let at = |a: i32, b: i32| {
                        let mut c = IVec3::ZERO;
                        c[axis] = side;
                        c[u] = a;
                        c[w] = b;
                        point(c)
                    };
                    let (p00, p10, p01, p11) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
                    if hash(seed ^ (k * 31 + 7)) < 0.5 {
                        tri(p00, p10, p11, k);
                        tri(p00, p11, p01, k + 1);
                    } else {
                        tri(p00, p10, p01, k);
                        tri(p10, p11, p01, k + 1);
                    }
                    k += 2;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rocks_stay_inside_their_box() {
        for seed in 0..50 {
            let half = Vec3::new(1.0 + seed as f32 * 0.1, 0.8, 2.0);
            let mesh = rock_mesh(half, seed);
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(ps)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
                panic!("positions");
            };
            for p in ps {
                let p = Vec3::from(*p);
                assert!(p.abs().cmple(half + 1e-4).all(), "{p} outside {half}");
            }
            // And it fills most of it.
            let max = ps.iter().fold(Vec3::ZERO, |m, p| m.max(Vec3::from(*p).abs()));
            assert!(max.cmpge(half * 0.75).all(), "{max} vs {half}");
        }
    }
}

/// What dresses a block: spawned with the block's `BlockView`, so it goes when the block does.
pub struct Dressing {
    /// The block it belongs to (`None`: stays put, e.g. on an indestructible roof).
    pub block: Option<usize>,
    pub transform: Transform,
    pub kind: DressingKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DressingKind {
    /// Coping along the top of a compound wall.
    EarthCap,
    /// Coping along a house's parapet.
    ConcreteCap,
    /// A rusty reinforcing bar sticking out of a broken wall.
    Rebar,
    /// A radio mast on a roof...
    Mast,
    /// ...and the lamp on top of it.
    Lamp,
    /// A chunk of rubble at the foot of a ruin (a small boulder).
    Rubble,
    /// One side of a door or window frame.
    Frame,
}

/// The dressing for the level: caps on wall tops, rebar on ruins, masts on house roofs, rubble
/// round ruins. All thin, small or flush with the blocks' boxes (at most 6 cm proud).
pub fn dressing(blocks: &[shared::level::Block]) -> Vec<Dressing> {
    use shared::level::{PALETTE_COMPOUND, PALETTE_HOUSE, PALETTE_RUIN};
    let mut out = Vec::new();
    // A cap over the top of a wall piece: a little wider than the wall (not longer, so the caps
    // of neighbouring pieces don't overlap and flicker).
    let cap = |b: &shared::level::Block| {
        let top = b.center.y + b.half_size.y;
        let thin_x = b.half_size.x < b.half_size.z;
        let size = Vec3::new(
            b.half_size.x * 2.0 + if thin_x { 0.12 } else { 0.0 },
            0.16,
            b.half_size.z * 2.0 + if thin_x { 0.0 } else { 0.12 },
        );
        Transform::from_translation(b.center.with_y(top - 0.05)).with_scale(size)
    };
    for (i, b) in blocks.iter().enumerate() {
        let ground = shared::terrain::height(b.center.x, b.center.z);
        let top = b.center.y + b.half_size.y;
        let height = b.half_size.y * 2.0;
        match b.palette {
            // Full-height stretches of compound wall (not the sills under firing slots, or the
            // stretches knocked down to vaulting height).
            PALETTE_COMPOUND if top - ground > 1.9 => {
                out.push(Dressing { block: Some(i), transform: cap(b), kind: DressingKind::EarthCap });
            }
            // A house's roof parapet (its pieces are 0.9 m tall, round the roof).
            PALETTE_HOUSE if (height - 0.9).abs() < 0.02 && top - ground > 6.0 => {
                out.push(Dressing { block: Some(i), transform: cap(b), kind: DressingKind::ConcreteCap });
            }
            // Ruins: rebar out of the broken tops, rubble at the foot.
            PALETTE_RUIN if height > 1.2 => {
                let seed = i as u32 * 7919;
                let long_x = b.half_size.x >= b.half_size.z;
                let len = if long_x { b.half_size.x } else { b.half_size.z };
                let bars = 2 + (hash(seed) * 2.0) as u32;
                for k in 0..bars {
                    let along = (hash(seed + k * 3 + 1) * 2.0 - 1.0) * len * 0.8;
                    let tall = 0.35 + hash(seed + k * 3 + 2) * 0.6;
                    let lean = (hash(seed + k * 3 + 3) - 0.5) * 0.7;
                    let at = b.center + if long_x { Vec3::X * along } else { Vec3::Z * along };
                    let tilt = if long_x { Quat::from_rotation_x(lean) } else { Quat::from_rotation_z(lean) };
                    out.push(Dressing {
                        block: Some(i),
                        transform: Transform::from_translation(at.with_y(top + tall / 2.0 - 0.1))
                            .with_rotation(tilt)
                            .with_scale(Vec3::new(0.05, tall, 0.05)),
                        kind: DressingKind::Rebar,
                    });
                }
                // A few chunks on the ground either side.
                for k in 0..3 {
                    let side = if hash(seed + 40 + k) < 0.5 { -1.0 } else { 1.0 };
                    let off_along = (hash(seed + 50 + k) * 2.0 - 1.0) * len;
                    let off_out = side * (if long_x { b.half_size.z } else { b.half_size.x } + 0.3 + hash(seed + 60 + k) * 1.2);
                    let (dx, dz) = if long_x { (off_along, off_out) } else { (off_out, off_along) };
                    let p = Vec3::new(b.center.x + dx, 0.0, b.center.z + dz);
                    let size = 0.18 + hash(seed + 70 + k) * 0.25;
                    out.push(Dressing {
                        block: None,
                        transform: Transform::from_translation(p.with_y(shared::terrain::height(p.x, p.z) + size * 0.3))
                            .with_scale(Vec3::splat(size)),
                        kind: DressingKind::Rubble,
                    });
                }
            }
            _ => {}
        }
    }
    // Masts on the house roofs: two, at opposite corners, inside the parapet.
    for st in shared::map::map().structures.iter().filter(|st| st.kind == shared::map::StructureKind::House && !st.ruined) {
        let roof = shared::terrain::height(st.x, st.z) + 6.4;
        let (w, d) = st.extent();
        for (k, (sx, sz)) in [(-1.0, -1.0), (1.0, 1.0)].into_iter().enumerate() {
            let tall = 2.6 + k as f32 * 0.9;
            let at = Vec3::new(st.x + sx * (w / 2.0 - 0.9), roof, st.z + sz * (d / 2.0 - 0.9));
            out.push(Dressing {
                block: None,
                transform: Transform::from_translation(at + Vec3::Y * tall / 2.0).with_scale(Vec3::new(0.08, tall, 0.08)),
                kind: DressingKind::Mast,
            });
            out.push(Dressing {
                block: None,
                transform: Transform::from_translation(at + Vec3::Y * (tall + 0.06)).with_scale(Vec3::splat(0.16)),
                kind: DressingKind::Lamp,
            });
        }
    }
    // A warning lamp on top of each comms mast's antenna.
    for st in shared::map::map().structures.iter().filter(|st| st.kind == shared::map::StructureKind::Mast && !st.ruined) {
        let top = shared::terrain::height(st.x, st.z) + 18.15;
        out.push(Dressing {
            block: None,
            transform: Transform::from_translation(Vec3::new(st.x, top, st.z)).with_scale(Vec3::splat(0.3)),
            kind: DressingKind::Lamp,
        });
    }
    out.extend(frames(blocks, &shared::level::openings()));
    out
}

/// Frames round doorways and windows: a lintel, two jambs and (for windows) a sill, each lying in
/// the wall piece beside the gap and standing a few centimetres proud of both faces. Each goes
/// with the piece it lies in.
fn frames(blocks: &[shared::level::Block], holes: &[shared::level::Aabb]) -> Vec<Dressing> {
    const PROUD: f32 = 0.04;
    let mut out = Vec::new();
    for hole in holes {
        let size = hole.max - hole.min;
        let along_x = size.x > size.z;
        let (width, thick) = if along_x { (size.x, size.z) } else { (size.z, size.x) };
        let bar = (0.08 + 0.02 * width).min(0.3);
        let mid = (hole.min + hole.max) / 2.0;
        // A bar centred `along` from the middle of the gap, at height `y`, `len` long along the
        // wall and `tall` high.
        let mut add = |along: f32, y: f32, len: f32, tall: f32| {
            let centre = if along_x { Vec3::new(mid.x + along, y, mid.z) } else { Vec3::new(mid.x, y, mid.z + along) };
            let scale = if along_x {
                Vec3::new(len, tall, thick + 2.0 * PROUD)
            } else {
                Vec3::new(thick + 2.0 * PROUD, tall, len)
            };
            let block = blocks.iter().position(|b| {
                let a = b.aabb();
                centre.cmpge(a.min - 0.01).all() && centre.cmple(a.max + 0.01).all()
            });
            out.push(Dressing { block, transform: Transform::from_translation(centre).with_scale(scale), kind: DressingKind::Frame });
        };
        add(0.0, hole.max.y + bar / 2.0, width + 2.0 * bar, bar);
        for side in [-1.0, 1.0] {
            add(side * (width + bar) / 2.0, mid.y, bar, size.y);
        }
        if hole.min.y > shared::terrain::height(mid.x, mid.z) + 0.2 {
            add(0.0, hole.min.y - bar / 2.0, width + 2.0 * bar, bar);
        }
    }
    out
}

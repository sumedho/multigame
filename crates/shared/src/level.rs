//! The level's solid blocks: the map's structures (tower, bunkers, walls) placed on the terrain,
//! plus crates scattered for cover. Built deterministically from the map file, so the client and
//! server agree on it without sending any level data.

use bevy::prelude::*;

pub use crate::map::arena_half;

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub center: Vec3,
    pub half_size: Vec3,
    /// Palette index, used only by the client for colouring.
    pub palette: u8,
}

impl Block {
    fn new(min: Vec3, size: Vec3, palette: u8) -> Self {
        let half_size = size * 0.5;
        Self { center: min + half_size, half_size, palette }
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::new(self.center, self.half_size)
    }
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn new(center: Vec3, half_size: Vec3) -> Self {
        Self { min: center - half_size, max: center + half_size }
    }

    /// True if the boxes overlap. Touching faces don't count, so a player standing exactly on top
    /// of a block isn't treated as inside it.
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min.cmplt(other.max).all() && self.max.cmpgt(other.min).all()
    }

    /// Where the segment `a -> b` first enters this box, as a fraction in `[0, 1]` of the way
    /// from `a` to `b` (slab method). `None` if it misses.
    pub fn segment_hit(&self, a: Vec3, b: Vec3) -> Option<f32> {
        let d = b - a;
        let mut t_min = 0.0f32;
        let mut t_max = 1.0f32;
        for axis in 0..3 {
            if d[axis].abs() < 1e-8 {
                if a[axis] < self.min[axis] || a[axis] > self.max[axis] {
                    return None;
                }
                continue;
            }
            let inv = 1.0 / d[axis];
            let mut t0 = (self.min[axis] - a[axis]) * inv;
            let mut t1 = (self.max[axis] - a[axis]) * inv;
            if t0 > t1 {
                core::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return None;
            }
        }
        Some(t_min)
    }
}

/// Small deterministic integer hash, so the same layout comes out on every platform.
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn rand01(seed: u32) -> f32 {
    (hash(seed) % 10_000) as f32 / 10_000.0
}

/// Blocks are sunk this far into the ground, so they sit flush on gentle slopes.
const SINK: f32 = 0.3;

fn on_ground(min_xz: (f32, f32), size: Vec3, ground: f32, palette: u8) -> Block {
    Block::new(Vec3::new(min_xz.0, ground - SINK, min_xz.1), size + Vec3::Y * SINK, palette)
}

/// The central tower: 8m tall, with a straight staircase of 1m steps up its +Z side.
fn tower(out: &mut Vec<Block>, x: f32, z: f32, g: f32) {
    out.push(on_ground((x - 3.0, z - 3.0), Vec3::new(6.0, 8.0, 6.0), g, 2));
    const STEP_DEPTH: f32 = 1.5;
    for h in 1..=7 {
        let sz = z + 3.0 + (7 - h) as f32 * STEP_DEPTH;
        out.push(on_ground((x - 1.5, sz), Vec3::new(3.0, h as f32, STEP_DEPTH), g, 3));
    }
}

/// A bunker: an 8x8m block, 3m tall, with steps (1m then 2m) up its +Z side.
fn bunker(out: &mut Vec<Block>, x: f32, z: f32, g: f32) {
    out.push(on_ground((x - 4.0, z - 4.0), Vec3::new(8.0, 3.0, 8.0), g, 0));
    out.push(on_ground((x - 4.0, z + 6.0), Vec3::new(2.0, 1.0, 2.0), g, 1));
    out.push(on_ground((x - 4.0, z + 4.0), Vec3::new(2.0, 2.0, 2.0), g, 1));
}

/// The game map's blocks.
pub fn blocks() -> Vec<Block> {
    build_blocks(crate::map::map(), crate::terrain::grid())
}

/// Palette indices (the client's colours): structures, then crates, sandbags, rocks, ruins.
pub const PALETTE_SANDBAGS: u8 = 7;
pub const PALETTE_ROCK: u8 = 8;
pub const PALETTE_RUIN: u8 = 9;

/// The blocks for any map and its terrain.
pub fn build_blocks(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> Vec<Block> {
    let mut out = Vec::new();
    for s in &m.structures {
        let g = grid.height(s.x, s.z);
        match s.kind.as_str() {
            "tower" => tower(&mut out, s.x, s.z, g),
            "bunker" => bunker(&mut out, s.x, s.z, g),
            "wall" => out.push(on_ground((s.x - s.w / 2.0, s.z - s.d / 2.0), Vec3::new(s.w, s.h, s.d), g, 0)),
            "sandbags" => {
                let h = if s.h > 0.0 { s.h } else { 1.1 };
                out.push(on_ground((s.x - s.w / 2.0, s.z - s.d / 2.0), Vec3::new(s.w, h, s.d), g, PALETTE_SANDBAGS));
            }
            "ruin" => ruin(&mut out, s, grid),
            "rocks" => rocks(&mut out, s, grid),
            other => panic!("unknown structure kind {other:?} in the map"),
        }
    }

    // Scattered crates for cover, kept off objectives, structures and the test range.
    let spread = m.half_size - m.terrain.edge_width - 5.0;
    for i in 0..m.crates.count {
        let k = m.crates.seed.wrapping_mul(7919).wrapping_add(i * 3);
        let x = (rand01(k) * 2.0 - 1.0) * spread;
        let z = (rand01(k + 1) * 2.0 - 1.0) * spread;
        let size = 1.0 + (rand01(k + 2) * 2.0).floor();
        let near = |cx: f32, cz: f32, r: f32| (x - cx).hypot(z - cz) < r;
        if m.structures.iter().any(|s| near(s.x, s.z, s.footprint() + 2.0))
            || near(m.test_range.x, m.test_range.z, m.test_range.radius + 3.0)
            || m.points.iter().any(|p| near(p.x, p.z, p.radius + 3.0))
        {
            continue;
        }
        let half = size / 2.0;
        let corners = [(-half, -half), (half, -half), (-half, half), (half, half)];
        let ground = corners.iter().map(|(dx, dz)| grid.height(x + dx, z + dz)).fold(f32::MAX, f32::min);
        let crate_block = on_ground((x - half, z - half), Vec3::splat(size), ground, 4 + (i % 3) as u8);
        // Keep bases and vehicle spawns clear.
        if crate::conquest::near_objective_in(m, grid, &crate_block.aabb()) {
            continue;
        }
        out.push(crate_block);
    }
    out
}

/// Broken walls round a `w` x `d` footprint (up to `h` tall), with gaps to get in through, and a
/// couple of pillars inside.
fn ruin(out: &mut Vec<Block>, s: &crate::map::StructureJson, grid: &crate::terrain::Grid) {
    const THICK: f32 = 0.6;
    const PIECE: f32 = 2.5;
    let top = if s.h > 0.0 { s.h } else { 3.0 };
    let (x0, z0, x1, z1) = (s.x - s.w / 2.0, s.z - s.d / 2.0, s.x + s.w / 2.0, s.z + s.d / 2.0);
    let mut k = s.seed.wrapping_mul(2654435761).wrapping_add(17);
    let mut next = || {
        k = k.wrapping_add(0x9E37_79B9);
        rand01(k)
    };
    // Each side in pieces; about a third are missing (doorways and breaches), the rest broken to
    // different heights.
    let sides = [(x0, z0, x1, z0), (x0, z1, x1, z1), (x0, z0, x0, z1), (x1, z0, x1, z1)];
    for (ax, az, bx, bz) in sides {
        let len = (bx - ax).abs().max((bz - az).abs());
        let pieces = (len / PIECE).ceil().max(1.0) as usize;
        for i in 0..pieces {
            if next() < 0.33 {
                continue;
            }
            let h = top * (0.35 + 0.65 * next());
            let t0 = i as f32 / pieces as f32;
            let t1 = (i + 1) as f32 / pieces as f32;
            let (px, pz) = (ax + (bx - ax) * t0, az + (bz - az) * t0);
            let (qx, qz) = (ax + (bx - ax) * t1, az + (bz - az) * t1);
            let (minx, minz) = (px.min(qx) - THICK / 2.0, pz.min(qz) - THICK / 2.0);
            let size = Vec3::new((qx - px).abs().max(0.0) + THICK, h, (qz - pz).abs().max(0.0) + THICK);
            let g = grid.height(minx + size.x / 2.0, minz + size.z / 2.0);
            out.push(on_ground((minx, minz), size, g, PALETTE_RUIN));
        }
    }
    for _ in 0..2 {
        let (px, pz) = (x0 + 2.0 + next() * (s.w - 4.0).max(0.0), z0 + 2.0 + next() * (s.d - 4.0).max(0.0));
        let h = top * (0.5 + 0.5 * next());
        out.push(on_ground((px - 0.5, pz - 0.5), Vec3::new(1.0, h, 1.0), grid.height(px, pz), PALETTE_RUIN));
    }
}

/// A cluster of boulders within `w` metres of the centre: `d` of them (default 6), up to `h`
/// metres big (default 3).
fn rocks(out: &mut Vec<Block>, s: &crate::map::StructureJson, grid: &crate::terrain::Grid) {
    let count = if s.d > 0.0 { s.d as u32 } else { 6 };
    let big = if s.h > 0.0 { s.h } else { 3.0 };
    let mut k = s.seed.wrapping_mul(2246822519).wrapping_add(5);
    let mut next = || {
        k = k.wrapping_add(0x9E37_79B9);
        rand01(k)
    };
    for _ in 0..count {
        // Spread over a disc (two uniform numbers, no trig: a square, rejected outside the circle).
        let (mut dx, mut dz) = (next() * 2.0 - 1.0, next() * 2.0 - 1.0);
        if dx * dx + dz * dz > 1.0 {
            dx *= 0.7;
            dz *= 0.7;
        }
        let (x, z) = (s.x + dx * s.w, s.z + dz * s.w);
        let size = Vec3::new(big * (0.4 + 0.6 * next()), big * (0.3 + 0.5 * next()), big * (0.4 + 0.6 * next()));
        // Sunk deeper than other blocks, so they look bedded into slopes.
        let g = grid.height(x, z) - size.y * 0.25;
        out.push(on_ground((x - size.x / 2.0, z - size.z / 2.0), size, g, PALETTE_ROCK));
    }
}

/// Yaw that faces the middle of the arena from `pos`. Yaw 0 faces -Z.
pub fn yaw_towards_center(pos: Vec3) -> f32 {
    // Forward for a yaw is (-sin, 0, -cos); we want it along -pos.
    pos.x.atan2(pos.z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Look;
    use crate::weapon::look_direction;

    #[test]
    fn spawns_face_the_middle() {
        for pos in [Vec3::new(-160.0, 3.0, 0.0), Vec3::new(160.0, 0.0, 0.0), Vec3::new(20.0, 0.0, -90.0)] {
            let dir = look_direction(&Look { yaw: yaw_towards_center(pos), pitch: 0.0 });
            let to_middle = (-pos).with_y(0.0).normalize();
            assert!(dir.dot(to_middle) > 0.99, "{pos} faces {dir}");
        }
    }
}

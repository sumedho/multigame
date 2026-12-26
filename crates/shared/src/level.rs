//! The level's solid blocks: the map's structures (tower, bunkers, walls) placed on the terrain,
//! plus crates scattered for cover. Built deterministically from the map file, so the client and
//! server agree on it without sending any level data.

use crate::map::StructureKind;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

pub use crate::map::arena_half;

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub center: Vec3,
    pub half_size: Vec3,
    /// Palette index, used only by the client for colouring.
    pub palette: u8,
    /// How much blast it takes to destroy (see `Explosion::wreck`); 0 = indestructible.
    pub toughness: u16,
}

impl Block {
    fn new(min: Vec3, size: Vec3, palette: u8) -> Self {
        let half_size = size * 0.5;
        Self { center: min + half_size, half_size, palette, toughness: 0 }
    }

    pub fn destructible(&self) -> bool {
        self.toughness > 0
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::new(self.center, self.half_size)
    }

    pub fn bottom(&self) -> f32 {
        self.center.y - self.half_size.y
    }

    pub fn top(&self) -> f32 {
        self.center.y + self.half_size.y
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

/// Which of the level's blocks have been destroyed (by index into the level's blocks). Lives on
/// the match entity and is replicated, so movement, shots and vehicle colliders agree on both
/// sides; a new round clears it.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Rubble {
    bits: Vec<u64>,
}

/// No rubble: the level as built. For things that don't care (spawn spots, the editor, tests).
pub static NO_RUBBLE: Rubble = Rubble { bits: Vec::new() };

impl Rubble {
    pub fn is_destroyed(&self, i: usize) -> bool {
        self.bits.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 == 1)
    }

    pub fn destroy(&mut self, i: usize) {
        if self.bits.len() <= i / 64 {
            self.bits.resize(i / 64 + 1, 0);
        }
        self.bits[i / 64] |= 1 << (i % 64);
    }

    pub fn count(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn clear(&mut self) {
        self.bits.clear();
    }
}

/// Destructible pieces are at most this long (and this tall), so a blast knocks a hole in a wall
/// rather than taking the whole thing.
const PIECE: f32 = 3.0;
const PIECE_HEIGHT: f32 = 4.0;

/// Toughness of ordinary destructible blocks (walls, crates, bridges) and of sandbags.
pub const TOUGHNESS: u16 = 100;
const SANDBAG_TOUGHNESS: u16 = 160;

/// Split a block into roughly equal pieces no longer than [`PIECE`] (and [`PIECE_HEIGHT`]).
fn chop(b: Block, out: &mut Vec<Block>) {
    let size = b.half_size * 2.0;
    let n = |len: f32, max: f32| (len / max - 0.05).ceil().max(1.0) as usize;
    let (nx, ny, nz) = (n(size.x, PIECE), n(size.y, PIECE_HEIGHT), n(size.z, PIECE));
    let piece = size / Vec3::new(nx as f32, ny as f32, nz as f32);
    let min = b.center - b.half_size;
    for ix in 0..nx {
        for iy in 0..ny {
            for iz in 0..nz {
                let at = min + piece * Vec3::new(ix as f32, iy as f32, iz as f32);
                out.push(Block { toughness: b.toughness, ..Block::new(at, piece, b.palette) });
            }
        }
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
pub const PALETTE_HOUSE: u8 = 10;
pub const PALETTE_FLOOR: u8 = 11;
pub const PALETTE_COMPOUND: u8 = 12;

/// More palette indices, for the building set: metal cladding (hangars, depots), prefab panels
/// (habs, guard rooms), steelwork (catwalks, railings, the mast's steps) and four container
/// colours.
pub const PALETTE_CLAD: u8 = 13;
pub const PALETTE_PREFAB: u8 = 14;
pub const PALETTE_FRAME: u8 = 15;
pub const PALETTE_CONTAINER: u8 = 16;
/// Tree trunks.
pub const PALETTE_TRUNK: u8 = 20;
/// How many palette entries there are.
pub const PALETTE_COUNT: usize = 21;

/// How thick a tree's trunk is (m).
const TRUNK: f32 = 0.9;

/// What can be blown up: trees, walls of all kinds, sandbags, crates, ruins and bridges; not towers,
/// bunkers, rocks, or buildings' floors, roofs, stairs and steelwork (so they stay standing).
fn toughness(kind: StructureKind, palette: u8) -> u16 {
    match kind {
        StructureKind::Wall | StructureKind::Ruin | StructureKind::Compound | StructureKind::Bridge | StructureKind::Tree => TOUGHNESS,
        StructureKind::Sandbags => SANDBAG_TOUGHNESS,
        StructureKind::House | StructureKind::Hab | StructureKind::Depot | StructureKind::Hangar | StructureKind::Containers | StructureKind::Gatehouse | StructureKind::Mast | StructureKind::Pillbox => match palette {
            PALETTE_FLOOR | PALETTE_FRAME | 2 | 3 => 0,
            0 | PALETTE_SANDBAGS => SANDBAG_TOUGHNESS,
            _ => TOUGHNESS,
        },
        StructureKind::Tower | StructureKind::Bunker | StructureKind::Rocks => 0,
    }
}

/// The blocks for any map and its terrain.
pub fn build_blocks(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> Vec<Block> {
    build(m, grid).0
}

/// The game map's doorways and windows (world boxes of the gaps), for the client to frame.
pub fn openings() -> Vec<Aabb> {
    build(crate::map::map(), crate::terrain::grid()).1
}

fn build(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> (Vec<Block>, Vec<Aabb>) {
    let mut out = Vec::new();
    let mut holes = Vec::new();
    for s in &m.structures {
        let g = grid.height(s.x, s.z);
        let start = out.len();
        match s.kind {
            // Built about the origin but on the ground as it is under each piece (they follow it),
            // then turned and put in place, like the buildings.
            StructureKind::Ruin | StructureKind::Rocks | StructureKind::Tree => {
                let local = crate::map::StructureJson { x: 0.0, z: 0.0, ..s.clone() };
                let height = |x: f32, z: f32| {
                    let p = turn(Vec3::new(x, 0.0, z), s.rot);
                    grid.height(s.x + p.x, s.z + p.z)
                };
                let mut blocks = Vec::new();
                match s.kind {
                    StructureKind::Ruin => ruin(&mut blocks, &local, &height),
                    StructureKind::Rocks => rocks(&mut blocks, &local, &height),
                    // (Rooted a little below the ground, for slopes.)
                    _ => {
                        let size = Vec3::new(TRUNK, if s.h > 0.0 { s.h } else { 8.0 }, TRUNK);
                        blocks.push(on_ground((-TRUNK / 2.0, -TRUNK / 2.0), size, height(0.0, 0.0) - 0.4, PALETTE_TRUNK));
                    }
                }
                let offset = Vec3::new(s.x, 0.0, s.z);
                for b in blocks {
                    let a = b.aabb();
                    let (p, q) = (turn(a.min, s.rot), turn(a.max, s.rot));
                    let (min, max) = (p.min(q) + offset, p.max(q) + offset);
                    out.push(Block { center: (min + max) / 2.0, half_size: (max - min) / 2.0, ..b });
                }
            }
            StructureKind::Bridge => bridge(&mut out, s, grid),
            // Built about the origin on flat ground, then turned and put in place.
            kind => {
                let mut kit = Kit::default();
                let (w, d) = s.size();
                let local = crate::map::StructureJson { x: 0.0, z: 0.0, w, d, ..s.clone() };
                match kind {
                    StructureKind::Tower => tower(&mut kit.blocks, 0.0, 0.0, 0.0),
                    StructureKind::Bunker => bunker(&mut kit.blocks, 0.0, 0.0, 0.0),
                    StructureKind::Wall => kit.blocks.push(on_ground((-w / 2.0, -d / 2.0), Vec3::new(w, s.h, d), 0.0, 0)),
                    StructureKind::Sandbags => {
                        let h = if s.h > 0.0 { s.h } else { 1.1 };
                        kit.blocks.push(on_ground((-w / 2.0, -d / 2.0), Vec3::new(w, h, d), 0.0, PALETTE_SANDBAGS));
                    }
                    StructureKind::House => house(&mut kit, &local),
                    StructureKind::Compound => compound(&mut kit, &local),
                    StructureKind::Hab => hab(&mut kit, &local),
                    StructureKind::Depot => depot(&mut kit, &local),
                    StructureKind::Hangar => hangar(&mut kit, &local),
                    StructureKind::Containers => containers(&mut kit, &local),
                    StructureKind::Gatehouse => gatehouse(&mut kit, &local),
                    StructureKind::Mast => mast(&mut kit),
                    StructureKind::Pillbox => pillbox(&mut kit, &local),
                    StructureKind::Ruin | StructureKind::Rocks | StructureKind::Bridge | StructureKind::Tree => unreachable!("built above"),
                }
                if s.ruined {
                    wreck(&mut kit, kind, s.seed);
                }
                let offset = Vec3::new(s.x, g, s.z);
                let place = |a: Aabb| {
                    let (p, q) = (turn(a.min, s.rot), turn(a.max, s.rot));
                    Aabb { min: p.min(q) + offset, max: p.max(q) + offset }
                };
                for b in kit.blocks {
                    let a = place(b.aabb());
                    out.push(Block { center: (a.min + a.max) / 2.0, half_size: (a.max - a.min) / 2.0, ..b });
                }
                holes.extend(kit.holes.into_iter().map(place));
            }
        }
        for b in &mut out[start..] {
            b.toughness = toughness(s.kind, b.palette);
        }
    }

    // Scattered crates for cover, kept off objectives, structures and the test range. On a
    // symmetric map they come in mirrored pairs (half as many places picked), so neither side gets
    // more cover.
    let spread = m.half_size - m.terrain.edge_width - 5.0;
    let mirror = |x: f32, z: f32| match m.terrain.symmetry {
        crate::map::Symmetry::Point => Some((-x, -z)),
        crate::map::Symmetry::MirrorX => Some((-x, z)),
        crate::map::Symmetry::None => None,
    };
    let picks = if mirror(0.0, 0.0).is_some() { m.crates.count / 2 } else { m.crates.count };
    let place_crate = |x: f32, z: f32, size: f32, palette: u8| -> Option<Block> {
        let near = |cx: f32, cz: f32, r: f32| (x - cx).hypot(z - cz) < r;
        if m.structures.iter().any(|s| near(s.x, s.z, s.footprint() + 2.0))
            // (Clear of the ground it levels too, which isn't mirrored.)
            || near(m.test_range.x, m.test_range.z, m.test_range.radius + 12.0)
            || m.points.iter().any(|p| near(p.x, p.z, p.radius + 3.0))
            // (Not in the sea, a river or a lake.)
            || grid.water_level(x, z).is_some()
        {
            return None;
        }
        let half = size / 2.0;
        let corners = [(-half, -half), (half, -half), (-half, half), (half, half)];
        let ground = corners.iter().map(|(dx, dz)| grid.height(x + dx, z + dz)).fold(f32::MAX, f32::min);
        let crate_block = Block { toughness: TOUGHNESS, ..on_ground((x - half, z - half), Vec3::splat(size), ground, palette) };
        // Keep bases and vehicle spawns clear.
        (!crate::conquest::near_objective_in(m, grid, &crate_block.aabb())).then_some(crate_block)
    };
    for i in 0..picks {
        let k = m.crates.seed.wrapping_mul(7919).wrapping_add(i * 3);
        let x = (rand01(k) * 2.0 - 1.0) * spread;
        let z = (rand01(k + 1) * 2.0 - 1.0) * spread;
        let size = 1.0 + (rand01(k + 2) * 2.0).floor();
        let palette = 4 + (i % 3) as u8;
        let Some(first) = place_crate(x, z, size, palette) else {
            continue;
        };
        match mirror(x, z) {
            Some((mx, mz)) => {
                // Both or neither (the test range isn't mirrored).
                if let Some(second) = place_crate(mx, mz, size, palette) {
                    out.push(first);
                    out.push(second);
                }
            }
            None => out.push(first),
        }
    }
    let mut chopped = Vec::with_capacity(out.len() * 2);
    for b in out {
        if b.destructible() { chop(b, &mut chopped) } else { chopped.push(b) }
    }
    (chopped, holes)
}

/// `p` turned `rot` quarter turns about the vertical (anticlockwise seen from above), as a
/// structure's own frame is turned into the world.
pub fn turned(p: Vec3, rot: u8) -> Vec3 {
    turn(p, rot)
}

fn turn(p: Vec3, rot: u8) -> Vec3 {
    match rot % 4 {
        0 => p,
        1 => Vec3::new(p.z, p.y, -p.x),
        2 => Vec3::new(-p.x, p.y, -p.z),
        _ => Vec3::new(-p.z, p.y, p.x),
    }
}

/// Broken walls round a `w` x `d` footprint (up to `h` tall), with gaps to get in through, and a
/// couple of pillars inside.
fn ruin(out: &mut Vec<Block>, s: &crate::map::StructureJson, height: &dyn Fn(f32, f32) -> f32) {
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
            let g = height(minx + size.x / 2.0, minz + size.z / 2.0);
            out.push(on_ground((minx, minz), size, g, PALETTE_RUIN));
        }
    }
    for _ in 0..2 {
        let (px, pz) = (x0 + 2.0 + next() * (s.w - 4.0).max(0.0), z0 + 2.0 + next() * (s.d - 4.0).max(0.0));
        let h = top * (0.5 + 0.5 * next());
        out.push(on_ground((px - 0.5, pz - 0.5), Vec3::new(1.0, h, 1.0), height(px, pz), PALETTE_RUIN));
    }
}

/// An axis-aligned box from `min` to `max`.
fn solid(out: &mut Vec<Block>, min: Vec3, max: Vec3, palette: u8) {
    if (max - min).min_element() > 0.01 {
        out.push(Block::new(min, max - min, palette));
    }
}

/// A gap in a wall: centred `at` metres along it, `width` wide, from `bottom` to `top` above the
/// wall's base. (A doorway has bottom 0; a window or firing slot has a sill.) `frame`: a proper
/// doorway or window, which the client draws a frame round (not slots and breaches).
#[derive(Clone, Copy)]
struct Opening {
    at: f32,
    width: f32,
    bottom: f32,
    top: f32,
    frame: bool,
}

/// A structure being built about the origin, on ground at y = 0: its blocks, and its doorways
/// and windows.
#[derive(Default)]
struct Kit {
    blocks: Vec<Block>,
    holes: Vec<Aabb>,
}

impl Kit {
    fn solid(&mut self, min: Vec3, max: Vec3, palette: u8) {
        solid(&mut self.blocks, min, max, palette);
    }

    /// A straight wall from `a0` to `a1` along X (`along_x`) or Z, at `f` on the other axis, from
    /// height `y0` to `y1`, with openings cut out.
    #[allow(clippy::too_many_arguments)]
    fn wall(&mut self, along_x: bool, a0: f32, a1: f32, f: f32, thick: f32, y0: f32, y1: f32, openings: &[Opening], palette: u8) {
        let to_box = |s0: f32, s1: f32, b0: f32, b1: f32| {
            if along_x {
                (Vec3::new(s0, b0, f - thick / 2.0), Vec3::new(s1, b1, f + thick / 2.0))
            } else {
                (Vec3::new(f - thick / 2.0, b0, s0), Vec3::new(f + thick / 2.0, b1, s1))
            }
        };
        let mut push = |s0: f32, s1: f32, b0: f32, b1: f32| {
            let (min, max) = to_box(s0, s1, b0, b1);
            solid(&mut self.blocks, min, max, palette);
        };
        let mut cursor = a0;
        let mut sorted = openings.to_vec();
        sorted.sort_by(|a, b| a.at.total_cmp(&b.at));
        for o in sorted {
            let (o0, o1) = ((a0 + o.at - o.width / 2.0).max(cursor), (a0 + o.at + o.width / 2.0).min(a1));
            if o1 <= o0 {
                continue;
            }
            push(cursor, o0, y0, y1);
            push(o0, o1, y0, y0 + o.bottom);
            push(o0, o1, y0 + o.top, y1);
            if o.frame {
                let (min, max) = to_box(o0, o1, y0 + o.bottom, (y0 + o.top).min(y1));
                self.holes.push(Aabb { min, max });
            }
            cursor = o1;
        }
        push(cursor, a1, y0, y1);
    }
}

/// Window positions along a wall of `len` metres: every `spacing`, clear of the corners and of
/// any doors.
fn windows(len: f32, spacing: f32, width: f32, doors: &[f32]) -> Vec<f32> {
    let count = ((len - 2.0) / spacing).floor().max(0.0) as usize;
    let start = (len - (count.saturating_sub(1)) as f32 * spacing) / 2.0;
    (0..count)
        .map(|i| start + i as f32 * spacing)
        .filter(|&at| at > 1.0 + width / 2.0 && at < len - 1.0 - width / 2.0)
        .filter(|&at| doors.iter().all(|d| (at - d).abs() > (width + DOOR_WIDTH) / 2.0 + 0.4))
        .collect()
}

const STORY: f32 = 3.2;
const HOUSE_WALL: f32 = 0.4;
const SLAB: f32 = 0.3;
const DOOR_WIDTH: f32 = 1.6;
const DOOR_HEIGHT: f32 = 2.4;
const STAIR_WIDTH: f32 = 1.4;
const STEPS: usize = 8;
const TREAD: f32 = 0.6;

/// A two-storey building `w` x `d` (default 14 x 10): doorways in the middle of both X-facing
/// walls (towards the bases) and one Z-facing wall, windows all round on both floors (too small
/// to climb through, but you can shoot through them), stairs up to the first floor along the
/// north wall and on up to a roof with a low parapet along the south wall.
fn house(kit: &mut Kit, s: &crate::map::StructureJson) {
    let g = 0.0;
    let (w, d) = s.size();
    let (x0, x1, z0, z1) = (s.x - w / 2.0, s.x + w / 2.0, s.z - d / 2.0, s.z + d / 2.0);
    let base = g - SINK;
    let t = HOUSE_WALL;
    // Inside faces of the walls.
    let (ix0, ix1, iz0, iz1) = (x0 + t, x1 - t, z0 + t, z1 - t);
    let top = g + 2.0 * STORY;
    let parapet = top + 0.9;
    // Which Z wall gets the third door varies with the seed.
    let south_door = s.seed.is_multiple_of(2);

    for story in 0..2 {
        let (y0, y1) = if story == 0 { (base, g + STORY) } else { (g + STORY, top) };
        // Openings are measured from the floor (the ground floor's walls start below ground).
        let sill = |h: f32| if story == 0 { h + (g - base) } else { h };
        let (win_w, spacing) = if story == 0 { (1.2, 3.0) } else { (1.4, 2.6) };
        let window = |at: f32| Opening { at, width: win_w, bottom: sill(1.0), top: sill(2.2), frame: true };
        let door = |at: f32| Opening { at, width: DOOR_WIDTH, bottom: 0.0, top: sill(DOOR_HEIGHT), frame: true };
        // X-facing walls (the full depth, so they meet the Z walls at the corners).
        for x in [x0 + t / 2.0, x1 - t / 2.0] {
            let doors: Vec<f32> = if story == 0 { vec![d / 2.0] } else { vec![] };
            let mut ops: Vec<Opening> = doors.iter().map(|&at| door(at)).collect();
            ops.extend(windows(d, spacing, win_w, &doors).into_iter().map(window));
            kit.wall(false, z0, z1, x, t, y0, y1, &ops, PALETTE_HOUSE);
        }
        // Z-facing walls, between the X walls.
        for (z, has_door) in [(z0 + t / 2.0, south_door), (z1 - t / 2.0, !south_door)] {
            let len = ix1 - ix0;
            // Off-centre door, clear of the stairs that run along the inside of this wall.
            let doors: Vec<f32> = if story == 0 && has_door { vec![len * 0.78] } else { vec![] };
            let mut ops: Vec<Opening> = doors.iter().map(|&at| door(at)).collect();
            ops.extend(windows(len, spacing, win_w, &doors).into_iter().map(window));
            kit.wall(true, ix0, ix1, z, t, y0, y1, &ops, PALETTE_HOUSE);
        }
    }
    // Roof parapet.
    for x in [x0 + t / 2.0, x1 - t / 2.0] {
        kit.wall(false, z0, z1, x, t, top, parapet, &[], PALETTE_HOUSE);
    }
    for z in [z0 + t / 2.0, z1 - t / 2.0] {
        kit.wall(true, ix0, ix1, z, t, top, parapet, &[], PALETTE_HOUSE);
    }

    // Stairs: ground to first floor along the north wall (going +X), first floor to roof along
    // the south wall (going -X). Each step is a solid column, so there's nothing to fall through.
    let riser = STORY / STEPS as f32;
    let run = TREAD * STEPS as f32;
    let (n0, n1) = (iz1 - STAIR_WIDTH, iz1);
    let (s0, s1) = (iz0, iz0 + STAIR_WIDTH);
    let up_x = ix0 + 1.0;
    let down_x = ix1 - 1.0;
    for k in 0..STEPS {
        let h = (k + 1) as f32 * riser;
        let ax = up_x + k as f32 * TREAD;
        kit.solid(Vec3::new(ax, base, n0), Vec3::new(ax + TREAD, g + h, n1), PALETTE_FLOOR);
        let bx = down_x - (k + 1) as f32 * TREAD;
        kit.solid(Vec3::new(bx, g + STORY, s0), Vec3::new(bx + TREAD, g + STORY + h, s1), PALETTE_FLOOR);
    }

    // Floors, with stairwells cut out over each flight.
    let slab = |kit: &mut Kit, y: f32, hole_x: (f32, f32), hole_z: (f32, f32)| {
        let out = &mut kit.blocks;
        let (hx0, hx1) = hole_x;
        let (hz0, hz1) = hole_z;
        solid(out, Vec3::new(ix0, y - SLAB, iz0), Vec3::new(ix1, y, hz0), PALETTE_FLOOR);
        solid(out, Vec3::new(ix0, y - SLAB, hz1), Vec3::new(ix1, y, iz1), PALETTE_FLOOR);
        solid(out, Vec3::new(ix0, y - SLAB, hz0), Vec3::new(hx0, y, hz1), PALETTE_FLOOR);
        solid(out, Vec3::new(hx1, y - SLAB, hz0), Vec3::new(ix1, y, hz1), PALETTE_FLOOR);
    };
    // A concrete ground floor (a step's worth above the ground, so the stairs start from it).
    kit.solid(Vec3::new(ix0, base, iz0), Vec3::new(ix1, g + 0.02, iz1), PALETTE_FLOOR);
    slab(kit, g + STORY, (up_x, up_x + run), (n0, n1));
    slab(kit, top, (down_x - run, down_x), (s0, s1));
}

/// A wall round a `w` x `d` yard (height `h`, default 2.6): a gate in the middle of each side,
/// chest-high firing slots along it, and a couple of collapsed stretches low enough to vault.
fn compound(kit: &mut Kit, s: &crate::map::StructureJson) {
    const THICK: f32 = 0.5;
    const GATE: f32 = 3.5;
    const PIECE: f32 = 2.8;
    let g = 0.0;
    let (w, d) = s.size();
    let h = if s.h > 0.0 { s.h } else { 2.6 };
    let (x0, x1, z0, z1) = (s.x - w / 2.0, s.x + w / 2.0, s.z - d / 2.0, s.z + d / 2.0);
    let base = g - SINK;
    let lift = g - base;
    let mut k = s.seed.wrapping_mul(2654435761).wrapping_add(99);
    let mut next = || {
        k = k.wrapping_add(0x9E37_79B9);
        rand01(k)
    };
    let sides = [(true, x0, x1, z0), (true, x0, x1, z1), (false, z0 + THICK, z1 - THICK, x0), (false, z0 + THICK, z1 - THICK, x1)];
    for (along_x, a0, a1, f) in sides {
        let len = a1 - a0;
        let f = if along_x {
            if f == z0 { z0 + THICK / 2.0 } else { z1 - THICK / 2.0 }
        } else if f == x0 {
            x0 + THICK / 2.0
        } else {
            x1 - THICK / 2.0
        };
        // Firing slots every PIECE metres, except by the gate.
        let mut ops = vec![Opening { at: len / 2.0, width: GATE, bottom: 0.0, top: h + lift + 1.0, frame: false }];
        let mut at = PIECE;
        while at < len - 1.0 {
            if (at - len / 2.0).abs() > GATE / 2.0 + 0.8 {
                ops.push(Opening { at, width: 0.5, bottom: lift + 1.15, top: lift + 1.7, frame: false });
            }
            at += PIECE;
        }
        // Knock a stretch down to vaulting height now and then.
        if next() < 0.5 {
            let at = if next() < 0.5 { len * 0.22 } else { len * 0.78 };
            ops.retain(|o| (o.at - at).abs() > 2.5);
            ops.push(Opening { at, width: 3.0, bottom: lift + 0.9, top: h + lift + 1.0, frame: false });
        }
        kit.wall(along_x, a0, a1, f, THICK, base, g + h, &ops, PALETTE_COMPOUND);
    }
}

// ---------------------------------------------------------------------------------------------
// The building set. Each is built about the origin on flat ground (y = 0), its front facing -Z,
// and turned into place by `rot`. They share the house's measurements (doors 1.6 x 2.4, windows
// you can shoot through but not climb through, 0.55 m steps, jump-up crates at most 1.2 m), and
// follow the same rules (see the README's "building set"): at least two ways in, short sightlines
// inside, height that costs exposure, and walls that break down to waist-high stubs.

/// The bottom of walls (sunk into the ground, like everything else).
const BASE: f32 = -SINK;

fn door(at: f32) -> Opening {
    Opening { at, width: DOOR_WIDTH, bottom: 0.0, top: SINK + DOOR_HEIGHT, frame: true }
}

/// A window `width` wide from `sill` to `head` above the floor (in a wall starting at `BASE`).
fn window(at: f32, width: f32, sill: f32, head: f32) -> Opening {
    Opening { at, width, bottom: SINK + sill, top: SINK + head, frame: true }
}

/// A firing slot (no frame).
fn slot(at: f32, width: f32) -> Opening {
    Opening { at, width, bottom: SINK + 1.15, top: SINK + 1.5, frame: false }
}

/// A run of steps (solid columns) from `from` (x, z of the first step's near corner) going
/// `dir` along X (`along_x`) or Z, `count` steps of `tread` rising `riser` each, `width` wide.
#[allow(clippy::too_many_arguments)]
fn steps(kit: &mut Kit, along_x: bool, from: (f32, f32), dir: f32, count: usize, tread: f32, riser: f32, width: f32, palette: u8) {
    for k in 0..count {
        let (a, b) = (k as f32 * tread * dir, (k + 1) as f32 * tread * dir);
        let top = (k + 1) as f32 * riser;
        let (min, max) = if along_x {
            (Vec3::new(from.0 + a.min(b), BASE, from.1), Vec3::new(from.0 + a.max(b), top, from.1 + width))
        } else {
            (Vec3::new(from.0, BASE, from.1 + a.min(b)), Vec3::new(from.0 + width, top, from.1 + a.max(b)))
        };
        kit.solid(min, max, palette);
    }
}

/// A stack of supply crates, `size` square and `h` tall, its near corner at (x, z).
fn crate_stack(kit: &mut Kit, x: f32, z: f32, size: f32, h: f32, palette: u8) {
    kit.solid(Vec3::new(x, BASE, z), Vec3::new(x + size, h, z + size), palette);
}

/// A seeded random number generator for a structure.
fn rng(seed: u32, salt: u32) -> impl FnMut() -> f32 {
    let mut k = seed.wrapping_mul(2654435761).wrapping_add(salt);
    move || {
        k = k.wrapping_add(0x9E37_79B9);
        rand01(k)
    }
}

/// Hab: a one-storey prefab, `w` x `d` (default 12 x 5). Doors at both ends (and, on odd seeds,
/// one in the back), a row of windows along the front (a gallery onto whatever it faces), fewer
/// at the back. Two crates by the back corner jump you up onto the flat roof: a view, but no
/// cover up there.
fn hab(kit: &mut Kit, s: &crate::map::StructureJson) {
    const H: f32 = 3.0;
    const T: f32 = 0.3;
    let (w, d) = s.size();
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let (ix0, ix1, iz0, iz1) = (x0 + T, x1 - T, z0 + T, z1 - T);
    for x in [x0 + T / 2.0, x1 - T / 2.0] {
        kit.wall(false, z0, z1, x, T, BASE, H, &[door(d / 2.0)], PALETTE_PREFAB);
    }
    let len = ix1 - ix0;
    let front: Vec<Opening> = windows(len, 2.4, 1.2, &[]).into_iter().map(|a| window(a, 1.2, 1.0, 2.0)).collect();
    kit.wall(true, ix0, ix1, z0 + T / 2.0, T, BASE, H, &front, PALETTE_PREFAB);
    let doors = if s.seed % 2 == 1 { vec![len * 0.3] } else { vec![] };
    let mut back: Vec<Opening> = doors.iter().map(|&a| door(a)).collect();
    back.extend(windows(len, 4.0, 1.2, &doors).into_iter().map(|a| window(a, 1.2, 1.0, 2.0)));
    kit.wall(true, ix0, ix1, z1 - T / 2.0, T, BASE, H, &back, PALETTE_PREFAB);
    kit.solid(Vec3::new(ix0, BASE, iz0), Vec3::new(ix1, 0.02, iz1), PALETTE_FLOOR);
    kit.solid(Vec3::new(x0, H, z0), Vec3::new(x1, H + 0.3, z1), PALETTE_FLOOR);
    crate_stack(kit, x1 - 1.2, z1, 1.2, 1.1, 5);
    crate_stack(kit, x1 - 2.4, z1, 1.2, 2.2, 4);
}

/// Depot: a warehouse `w` x `d` (default 22 x 16), 6 m tall. Loading doors at both ends, a door
/// in each long side, rows of shelving and crates inside (head-high and waist-high: close
/// quarters, short sightlines), and a mezzanine along the back with high windows to shoot out of.
fn depot(kit: &mut Kit, s: &crate::map::StructureJson) {
    const H: f32 = 6.0;
    const T: f32 = 0.4;
    const MEZZ: f32 = 3.2;
    let (w, d) = s.size();
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let (ix0, ix1, iz0, iz1) = (x0 + T, x1 - T, z0 + T, z1 - T);
    // The loading doors are towards the front, leaving the back for the mezzanine and its stairs.
    let load_at = d * 0.36;
    for x in [x0 + T / 2.0, x1 - T / 2.0] {
        let ops = [
            Opening { at: load_at, width: 3.0, bottom: 0.0, top: SINK + 3.5, frame: true },
            window(d * 0.8, 1.2, 4.0, 5.0),
        ];
        kit.wall(false, z0, z1, x, T, BASE, H, &ops, PALETTE_CLAD);
    }
    let len = ix1 - ix0;
    let front_doors = [len * 0.3];
    let mut front: Vec<Opening> = front_doors.iter().map(|&a| door(a)).collect();
    front.extend(windows(len, 4.0, 1.2, &front_doors).into_iter().map(|a| window(a, 1.2, 1.0, 2.2)));
    kit.wall(true, ix0, ix1, z0 + T / 2.0, T, BASE, H, &front, PALETTE_CLAD);
    let back_doors = [len * 0.7];
    let mut back: Vec<Opening> = back_doors.iter().map(|&a| door(a)).collect();
    back.extend(windows(len, 3.0, 1.4, &[]).into_iter().map(|a| window(a, 1.4, 4.0, 5.0)));
    kit.wall(true, ix0, ix1, z1 - T / 2.0, T, BASE, H, &back, PALETTE_CLAD);
    kit.solid(Vec3::new(ix0, BASE, iz0), Vec3::new(ix1, 0.02, iz1), PALETTE_FLOOR);
    kit.solid(Vec3::new(x0, H, z0), Vec3::new(x1, H + 0.3, z1), PALETTE_FLOOR);
    // Mezzanine along the back wall, stairs up to it in front of it at the +X end, a rail
    // along its edge.
    let mz0 = iz1 - 3.0;
    kit.solid(Vec3::new(ix0, MEZZ - 0.3, mz0), Vec3::new(ix1, MEZZ, iz1), PALETTE_FLOOR);
    let run = 0.6 * STEPS as f32;
    let stair_x = ix1 - 1.0 - run;
    steps(kit, true, (stair_x, mz0 - STAIR_WIDTH), 1.0, STEPS, 0.6, MEZZ / STEPS as f32, STAIR_WIDTH, PALETTE_FLOOR);
    kit.solid(Vec3::new(ix0, MEZZ, mz0), Vec3::new(ix1 - 2.4, MEZZ + 1.0, mz0 + 0.12), PALETTE_FRAME);
    // Two rows of shelving, either side of the aisle between the loading doors.
    let aisle = z0 + load_at;
    let mut next = rng(s.seed, 31);
    for row_z in [iz0 + 1.4, aisle + 2.1] {
        if row_z + 1.0 > mz0 - STAIR_WIDTH - 1.2 {
            continue;
        }
        let mut x = ix0 + 2.5;
        while x + 3.0 < ix1 - 2.5 {
            let h = if next() < 0.5 { 2.2 } else { 1.2 };
            kit.solid(Vec3::new(x, BASE, row_z), Vec3::new(x + 4.0, h, row_z + 1.0), 4 + (next() * 3.0) as u8);
            x += 4.0 + 1.8;
        }
    }
}

/// Hangar: `w` x `d` (default 26 x 18), 8 m tall, open at both ends so vehicles drive through
/// it (a 10 m wide, 6 m tall doorway). Infantry doors and windows in the long sides, crates
/// along them, and a catwalk round each long wall at 4 m with windows to shoot out of: an arena
/// with a split level, and a place tanks can go but don't want to stay.
fn hangar(kit: &mut Kit, s: &crate::map::StructureJson) {
    const H: f32 = 8.0;
    const T: f32 = 0.4;
    const WALK: f32 = 4.0;
    const WALK_WIDTH: f32 = 1.6;
    let (w, d) = s.size();
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let (ix0, ix1, iz0, iz1) = (x0 + T, x1 - T, z0 + T, z1 - T);
    for x in [x0 + T / 2.0, x1 - T / 2.0] {
        let ops = [Opening { at: d / 2.0, width: 10.0_f32.min(d - 4.0), bottom: 0.0, top: SINK + 6.0, frame: true }];
        kit.wall(false, z0, z1, x, T, BASE, H, &ops, PALETTE_CLAD);
    }
    let len = ix1 - ix0;
    for z in [z0 + T / 2.0, z1 - T / 2.0] {
        let doors = [len / 2.0];
        let mut ops: Vec<Opening> = doors.iter().map(|&a| door(a)).collect();
        ops.extend(windows(len, 4.0, 1.2, &doors).into_iter().map(|a| window(a, 1.2, 1.0, 2.2)));
        ops.extend(windows(len, 4.0, 1.4, &[]).into_iter().map(|a| window(a, 1.4, WALK + 1.0, WALK + 2.2)));
        kit.wall(true, ix0, ix1, z, T, BASE, H, &ops, PALETTE_CLAD);
    }
    kit.solid(Vec3::new(x0, H, z0), Vec3::new(x1, H + 0.3, z1), PALETTE_FLOOR);
    // Catwalks: the +Z one's stairs at the -X end, the -Z one's at the +X end (so the hangar is
    // the same both ways round).
    let riser = WALK / STEPS as f32;
    let run = 0.6 * STEPS as f32;
    for (side, wz0) in [(1.0f32, iz1 - WALK_WIDTH), (-1.0, iz0)] {
        let (walk_x0, walk_x1, from_x) = if side > 0.0 {
            (ix0 + 1.0 + run, ix1, ix0 + 1.0)
        } else {
            (ix0, ix1 - 1.0 - run, ix1 - 1.0)
        };
        steps(kit, true, (from_x, wz0), side, STEPS, 0.6, riser, WALK_WIDTH, PALETTE_FRAME);
        kit.solid(Vec3::new(walk_x0, WALK - 0.3, wz0), Vec3::new(walk_x1, WALK, wz0 + WALK_WIDTH), PALETTE_FRAME);
        let rail_z = if side > 0.0 { wz0 } else { wz0 + WALK_WIDTH - 0.12 };
        kit.solid(Vec3::new(walk_x0, WALK, rail_z), Vec3::new(walk_x1, WALK + 1.0, rail_z + 0.12), PALETTE_FRAME);
    }
    // Crates along the long walls, clear of the lane down the middle, the doors and the stairs.
    let mut next = rng(s.seed, 47);
    for side in [1.0f32, -1.0] {
        let near = if side > 0.0 { iz1 - WALK_WIDTH - 1.3 } else { iz0 + WALK_WIDTH + 0.1 };
        for k in 0..3 {
            let span = (len - 2.0 * (run + 2.0)).max(4.0);
            let x = ix0 + run + 2.0 + span * (k as f32 + 0.2 + next() * 0.6) / 3.0;
            if x.abs() < 2.5 {
                continue;
            }
            let h = if next() < 0.5 { 2.2 } else { 1.2 };
            crate_stack(kit, x, near, 1.2, h, 4 + (next() * 3.0) as u8);
        }
    }
}

/// Container yard: shipping containers (6 x 2.4 x 2.4) in rows along X, `w` x `d` (default
/// 24 x 18), with 3 m lanes between the rows. Some slots are empty (ways across), some
/// containers are open-ended (walk-through), some are stacked two high. A crate at the end of
/// each row jumps you onto the single-height ones: a second level to fight on.
fn containers(kit: &mut Kit, s: &crate::map::StructureJson) {
    const L: f32 = 6.0;
    const W: f32 = 2.4;
    const H: f32 = 2.4;
    const LANE: f32 = 3.0;
    let (w, d) = s.size();
    let cols = (w / L).floor().max(1.0) as i32;
    let rows = ((d + LANE) / (W + LANE)).floor().max(1.0) as i32;
    let x_start = -(cols as f32) * L / 2.0;
    let z_start = -(rows as f32 * W + (rows - 1) as f32 * LANE) / 2.0;
    let mut next = rng(s.seed, 83);
    for r in 0..rows {
        let z0 = z_start + r as f32 * (W + LANE);
        let z1 = z0 + W;
        let mut step_done = false;
        for c in 0..cols {
            let roll = next();
            let (stack, colour, upper) = (next(), next(), next());
            if roll < 0.2 {
                continue;
            }
            let x0 = x_start + c as f32 * L + 0.1;
            let x1 = x0 + L - 0.2;
            let palette = PALETTE_CONTAINER + (colour * 4.0).min(3.0) as u8;
            if roll < 0.35 {
                // Open-ended: two sides and a roof.
                kit.solid(Vec3::new(x0, BASE, z0), Vec3::new(x1, H, z0 + 0.12), palette);
                kit.solid(Vec3::new(x0, BASE, z1 - 0.12), Vec3::new(x1, H, z1), palette);
                kit.solid(Vec3::new(x0, H - 0.12, z0 + 0.12), Vec3::new(x1, H, z1 - 0.12), palette);
            } else {
                kit.solid(Vec3::new(x0, BASE, z0), Vec3::new(x1, H, z1), palette);
            }
            if stack < 0.35 {
                let palette = PALETTE_CONTAINER + (upper * 4.0).min(3.0) as u8;
                kit.solid(Vec3::new(x0, H, z0), Vec3::new(x1, 2.0 * H, z1), palette);
            } else if !step_done && roll >= 0.35 {
                // A crate in the lane to jump up from.
                let z = if r % 2 == 0 { z0 - 1.3 } else { z1 + 0.1 };
                crate_stack(kit, x0 + 0.4, z, 1.2, 1.2, 5);
                step_done = true;
            }
        }
    }
}

/// Gatehouse: a checkpoint over a road running along Z (the road 8 m wide), `w` wide (default
/// 22). Pillars and a beam over the road, a guard room on the -X side (windows onto the road,
/// door at the back, a parapet roof you jump up to from crates), a fence with firing slots on the
/// +X side and a sandbag nest in front of it, and two barriers that narrow the road: a choke for
/// vehicles; infantry go round.
fn gatehouse(kit: &mut Kit, s: &crate::map::StructureJson) {
    const R: f32 = 4.0;
    const H: f32 = 3.0;
    const T: f32 = 0.3;
    let (w, _) = s.size();
    for sx in [-1.0f32, 1.0] {
        let x = sx * (R + 0.5);
        kit.solid(Vec3::new(x - 0.5, BASE, -0.5), Vec3::new(x + 0.5, 5.6, 0.5), PALETTE_FRAME);
    }
    kit.solid(Vec3::new(-R - 1.0, 4.8, -0.5), Vec3::new(R + 1.0, 5.6, 0.5), PALETTE_FRAME);
    // Guard room.
    let (gx0, gx1, gz0, gz1) = (-R - 1.0 - 5.0, -R - 1.0, -2.5, 2.5);
    kit.wall(false, gz0, gz1, gx1 - T / 2.0, T, BASE, H, &[window(1.3, 1.0, 1.0, 2.0), window(3.7, 1.0, 1.0, 2.0)], PALETTE_PREFAB);
    kit.wall(false, gz0, gz1, gx0 + T / 2.0, T, BASE, H, &[window(2.5, 1.0, 1.0, 2.0)], PALETTE_PREFAB);
    let len = gx1 - gx0 - 2.0 * T;
    kit.wall(true, gx0 + T, gx1 - T, gz0 + T / 2.0, T, BASE, H, &[window(len / 2.0, 1.2, 1.0, 2.0)], PALETTE_PREFAB);
    kit.wall(true, gx0 + T, gx1 - T, gz1 - T / 2.0, T, BASE, H, &[door(len * 0.65)], PALETTE_PREFAB);
    kit.solid(Vec3::new(gx0 + T, BASE, gz0 + T), Vec3::new(gx1 - T, 0.02, gz1 - T), PALETTE_FLOOR);
    kit.solid(Vec3::new(gx0, H, gz0), Vec3::new(gx1, H + 0.3, gz1), PALETTE_FLOOR);
    let roof = H + 0.3;
    kit.wall(true, gx0, gx1, gz0 + T / 2.0, T, roof, roof + 0.9, &[], PALETTE_PREFAB);
    kit.wall(false, gz0 + T, gz1 - T, gx0 + T / 2.0, T, roof, roof + 0.9, &[], PALETTE_PREFAB);
    kit.wall(false, gz0 + T, gz1 - T, gx1 - T / 2.0, T, roof, roof + 0.9, &[], PALETTE_PREFAB);
    // The back parapet has a gap over the crates.
    let gap = Opening { at: 1.8, width: 2.0, bottom: 0.0, top: 2.0, frame: false };
    kit.wall(true, gx0, gx1, gz1 - T / 2.0, T, roof, roof + 0.9, &[gap], PALETTE_PREFAB);
    crate_stack(kit, gx0, gz1, 1.2, 1.1, 5);
    crate_stack(kit, gx0 + 1.2, gz1, 1.2, 2.2, 4);
    // Fences either side.
    let mut slots = Vec::new();
    let mut at = 1.6;
    while at < w / 2.0 - R - 1.5 {
        slots.push(slot(at, 0.5));
        at += 2.8;
    }
    kit.wall(true, R + 1.0, w / 2.0, 0.0, 0.4, BASE, 2.4, &slots, PALETTE_COMPOUND);
    if gx0 - 0.5 > -w / 2.0 {
        kit.wall(true, -w / 2.0, gx0, 0.0, 0.4, BASE, 2.4, &[], PALETTE_COMPOUND);
    }
    // Sandbag nest in front of the fence, and the barriers narrowing the road.
    kit.solid(Vec3::new(R + 2.0, BASE, -3.6), Vec3::new(R + 5.0, 1.1, -3.0), PALETTE_SANDBAGS);
    kit.solid(Vec3::new(R + 4.4, BASE, -3.0), Vec3::new(R + 5.0, 1.1, -1.2), PALETTE_SANDBAGS);
    kit.solid(Vec3::new(-R, BASE, -4.6), Vec3::new(-R + 2.4, 0.9, -4.0), 0);
    kit.solid(Vec3::new(R - 2.4, BASE, 4.0), Vec3::new(R, 0.9, 4.6), 0);
}

/// Comms mast: a 2 m core 12 m tall with a stair of open steps winding round it (three turns)
/// to a small railed lookout on top, and an antenna above: a landmark, and the best view on the
/// map from somewhere with nowhere to hide (and no roof against aircraft).
fn mast(kit: &mut Kit) {
    const TOP: f32 = 12.0;
    const RISE: f32 = 0.5;
    kit.solid(Vec3::new(-1.0, BASE, -1.0), Vec3::new(1.0, TOP, 1.0), 2);
    kit.solid(Vec3::new(-0.2, TOP, -0.2), Vec3::new(0.2, TOP + 6.0, 0.2), PALETTE_FRAME);
    // The ring round the core in four 4 x 2 m stretches (a pinwheel), each two 2 x 2 m steps.
    let stretches: [[(f32, f32, f32, f32); 2]; 4] = [
        [(-3.0, -1.0, -3.0, -1.0), (-1.0, 1.0, -3.0, -1.0)],
        [(1.0, 3.0, -3.0, -1.0), (1.0, 3.0, -1.0, 1.0)],
        [(1.0, 3.0, 1.0, 3.0), (-1.0, 1.0, 1.0, 3.0)],
        [(-3.0, -1.0, 1.0, 3.0), (-3.0, -1.0, -1.0, 1.0)],
    ];
    let count = (TOP / RISE) as usize;
    for k in 0..count {
        let (x0, x1, z0, z1) = stretches[(k / 2) % 4][k % 2];
        let top = (k + 1) as f32 * RISE;
        kit.solid(Vec3::new(x0, top - 0.25, z0), Vec3::new(x1, top, z1), PALETTE_FRAME);
    }
    // The lookout: over the first stretch only (anywhere else would be in the way of your head
    // on the last turn up), with the core's top and the last step; rails round its outer edges.
    kit.solid(Vec3::new(-3.0, TOP - 0.25, -3.0), Vec3::new(1.0, TOP, -1.0), PALETTE_FRAME);
    kit.solid(Vec3::new(-3.0, TOP, -3.0), Vec3::new(1.0, TOP + 1.0, -2.88), PALETTE_FRAME);
    kit.solid(Vec3::new(0.88, TOP, -2.88), Vec3::new(1.0, TOP + 1.0, -1.0), PALETTE_FRAME);
    kit.solid(Vec3::new(-3.0, TOP, -2.88), Vec3::new(-2.88, TOP + 1.0, 1.0), PALETTE_FRAME);
}

/// Pillbox: a squat concrete box `w` x `d` (default 7 x 6), thick walls (they take a lot of
/// blasting), firing slits along the front and sides, the door at the back, a heavy roof.
fn pillbox(kit: &mut Kit, s: &crate::map::StructureJson) {
    const H: f32 = 2.6;
    const T: f32 = 0.8;
    let (w, d) = s.size();
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let len = w - 2.0 * T;
    let front = [slot(len * 0.2, 1.4), slot(len * 0.5, 1.4), slot(len * 0.8, 1.4)];
    kit.wall(true, x0 + T, x1 - T, z0 + T / 2.0, T, BASE, H, &front, 0);
    kit.wall(true, x0 + T, x1 - T, z1 - T / 2.0, T, BASE, H, &[door(len / 2.0)], 0);
    for x in [x0 + T / 2.0, x1 - T / 2.0] {
        kit.wall(false, z0, z1, x, T, BASE, H, &[slot(d * 0.4, 1.0)], 0);
    }
    kit.solid(Vec3::new(x0 + T, BASE, z0 + T), Vec3::new(x1 - T, 0.02, z1 - T), PALETTE_FLOOR);
    kit.solid(Vec3::new(x0 - 0.2, H, z0 - 0.2), Vec3::new(x1 + 0.2, H + 0.6, z1 + 0.2), PALETTE_FLOOR);
}

/// Turn a built structure into its ruin: the roof gone, upper storeys mostly gone (what's left
/// still stands on something), ground-floor walls broken down to stubs, and a few breaches.
/// Floors, stairs and steelwork stay. Deterministic from the seed, in the structure's own frame,
/// so a ruin and its mirror image match.
fn wreck(kit: &mut Kit, kind: StructureKind, seed: u32) {
    let mut next = rng(seed, 211);
    let slabs = |b: &Block| toughness(kind, b.palette) == 0 && b.half_size.y < 0.4 && b.half_size.x.min(b.half_size.z) > 1.5;
    let roof = kit.blocks.iter().filter(|b| slabs(b)).map(Block::top).fold(f32::MIN, f32::max);
    let mut pieces = Vec::new();
    let mut fixed = Vec::new();
    let mut floors = Vec::new();
    for b in kit.blocks.drain(..) {
        if toughness(kind, b.palette) == 0 {
            if slabs(&b) && roof > 3.0 && b.top() >= roof - 0.01 {
                continue;
            }
            if b.bottom() > 1.0 {
                // Upper floors and catwalks: in pieces, only some of which stay (below). Stairs
                // up from them go.
                if slabs(&b) {
                    chop(b, &mut floors);
                }
                continue;
            }
            fixed.push(b);
        } else {
            chop(b, &mut pieces);
        }
    }
    pieces.sort_by(|a, b| a.bottom().total_cmp(&b.bottom()));
    let mut kept: Vec<(Block, bool)> = Vec::new();
    for mut p in pieces {
        if p.bottom() > 1.0 {
            // Upper: only on a piece below that's still whole, and then only sometimes.
            let resting = kept.iter().any(|(q, whole)| {
                *whole
                    && (q.top() - p.bottom()).abs() < 0.05
                    && (q.center.x - p.center.x).abs() < q.half_size.x + p.half_size.x - 0.05
                    && (q.center.z - p.center.z).abs() < q.half_size.z + p.half_size.z - 0.05
            });
            if !resting || next() < 0.5 {
                continue;
            }
            p.palette = PALETTE_RUIN;
            kept.push((p, false));
            continue;
        }
        let r = next();
        if r < 0.2 {
            continue;
        }
        let whole = r < 0.45;
        if !whole {
            let top = p.top();
            let new_top = (p.bottom() + (top - p.bottom()) * (0.35 + 0.65 * next())).max(0.9).min(top);
            let min = p.center - p.half_size;
            p = Block { toughness: p.toughness, ..Block::new(min, Vec3::new(p.half_size.x * 2.0, new_top - min.y, p.half_size.z * 2.0), p.palette) };
        }
        p.palette = PALETTE_RUIN;
        kept.push((p, whole));
    }
    // What's left of the upper floors: the pieces against a wall that's still whole up to them.
    let near = |a: &Block, b: &Block| {
        (a.center.x - b.center.x).abs() < a.half_size.x + b.half_size.x + 0.1
            && (a.center.z - b.center.z).abs() < a.half_size.z + b.half_size.z + 0.1
    };
    for f in floors {
        if kept.iter().any(|(q, whole)| *whole && q.top() >= f.bottom() - 0.05 && near(q, &f)) {
            fixed.push(f);
        }
    }
    kit.blocks = fixed;
    kit.blocks.extend(kept.into_iter().map(|(p, _)| p));
    kit.holes.clear();
}

/// A bridge `w` x `d`, spanning the longer side: a deck level with the higher bank (so you walk
/// on and off it), with railings along both sides.
fn bridge(out: &mut Vec<Block>, s: &crate::map::StructureJson, grid: &crate::terrain::Grid) {
    let (w, d) = (s.w.max(2.0), s.d.max(2.0));
    let along_x = w >= d;
    let (len, width) = if along_x { (w, d) } else { (d, w) };
    let end = |sign: f32| {
        if along_x { grid.height(s.x + sign * len / 2.0, s.z) } else { grid.height(s.x, s.z + sign * len / 2.0) }
    };
    let top = end(-1.0).max(end(1.0)) + 0.1;
    let (hx, hz) = if along_x { (len / 2.0, width / 2.0) } else { (width / 2.0, len / 2.0) };
    solid(out, Vec3::new(s.x - hx, top - 0.6, s.z - hz), Vec3::new(s.x + hx, top, s.z + hz), PALETTE_FLOOR);
    // Steps down off the end on a lower bank, so you can walk on and off.
    for sign in [-1.0f32, 1.0] {
        let mut k = 1;
        loop {
            let h = top - k as f32 * 0.4;
            let (a, b) = (len / 2.0 + (k - 1) as f32 * 0.6, len / 2.0 + k as f32 * 0.6);
            let (cx, cz) = if along_x { (s.x + sign * (a + b) / 2.0, s.z) } else { (s.x, s.z + sign * (a + b) / 2.0) };
            let ground = grid.height(cx, cz);
            if h <= ground + 0.05 || k > 12 {
                break;
            }
            let (min, max) = if along_x {
                let (x0, x1) = if sign > 0.0 { (s.x + a, s.x + b) } else { (s.x - b, s.x - a) };
                (Vec3::new(x0, ground - SINK, s.z - hz), Vec3::new(x1, h, s.z + hz))
            } else {
                let (z0, z1) = if sign > 0.0 { (s.z + a, s.z + b) } else { (s.z - b, s.z - a) };
                (Vec3::new(s.x - hx, ground - SINK, z0), Vec3::new(s.x + hx, h, z1))
            };
            solid(out, min, max, PALETTE_FLOOR);
            k += 1;
        }
    }
    for side in [-1.0, 1.0] {
        let (min, max) = if along_x {
            (Vec3::new(s.x - hx, top, s.z + side * hz - 0.15), Vec3::new(s.x + hx, top + 1.0, s.z + side * hz + 0.15))
        } else {
            (Vec3::new(s.x + side * hx - 0.15, top, s.z - hz), Vec3::new(s.x + side * hx + 0.15, top + 1.0, s.z + hz))
        };
        solid(out, min, max, PALETTE_HOUSE);
    }
}

/// A cluster of boulders within `w` metres of the centre: `d` of them (default 6), up to `h`
/// metres big (default 3).
fn rocks(out: &mut Vec<Block>, s: &crate::map::StructureJson, height: &dyn Fn(f32, f32) -> f32) {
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
        let g = height(x, z) - size.y * 0.25;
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

    /// Walks a player round `route` (points in the first unruined `kind` building's own frame;
    /// `true` to hold jump on the way to a point), and says how high above the building's ground
    /// they end up.
    fn walk(kind: StructureKind, route: &[(f32, f32, bool)]) -> f32 {
        use crate::movement::step_player;
        use crate::protocol::{PlayerInput, Position, Velocity};
        let s = crate::map::map().structures.iter().find(|s| s.kind == kind && !s.ruined).unwrap_or_else(|| panic!("no {kind} on the map"));
        let g = crate::terrain::height(s.x, s.z);
        let world = |x: f32, z: f32| Vec3::new(s.x, 0.0, s.z) + turn(Vec3::new(x, 0.0, z), s.rot);
        let start = world(route[0].0, route[0].1);
        let mut pos = Position(start.with_y(crate::terrain::height_at(start).max(g + 0.03)));
        let mut vel = Velocity(Vec3::ZERO);
        let mut look = Look { yaw: 0.0, pitch: 0.0 };
        for &(x, z, jump) in &route[1..] {
            let target = world(x, z);
            for _ in 0..640 {
                let d = (target - pos.0).with_y(0.0);
                if d.length() < 0.25 {
                    break;
                }
                let input = PlayerInput { forward: 1, jump, look: Look { yaw: (-d.x).atan2(-d.z), pitch: 0.0 }, ..default() };
                step_player(&mut pos, &mut vel, &mut look, &input, true, &[], None, &NO_RUBBLE);
            }
            assert!((target - pos.0).with_y(0.0).length() < 0.5, "{kind}: stuck at {} on the way to ({x}, {z})", pos.0);
        }
        // Settle.
        for _ in 0..64 {
            step_player(&mut pos, &mut vel, &mut look, &PlayerInput::default(), true, &[], None, &NO_RUBBLE);
        }
        pos.y - g
    }

    #[test]
    fn the_mast_can_be_climbed() {
        let mut route = vec![(-2.0, -5.0, false)];
        let stretches = [
            [(-2.0, -2.0), (0.0, -2.0)],
            [(2.0, -2.0), (2.0, 0.0)],
            [(2.0, 2.0), (0.0, 2.0)],
            [(-2.0, 2.0), (-2.0, 0.0)],
        ];
        for k in 0..24 {
            let (x, z) = stretches[(k / 2) % 4][k % 2];
            route.push((x, z, false));
        }
        route.push((-2.0, -2.0, false));
        route.push((0.3, -2.0, false));
        let up = walk(StructureKind::Mast, &route);
        assert!((up - 12.0).abs() < 0.1, "{up}");
    }

    #[test]
    fn catwalks_mezzanines_and_roofs_can_be_reached() {
        let catwalk = walk(StructureKind::Hangar, &[(-10.0, 4.0, false), (-12.1, 4.0, false), (-12.1, 7.8, false), (-6.0, 7.8, false), (0.0, 7.8, false)]);
        assert!((catwalk - 4.0).abs() < 0.1, "hangar catwalk: {catwalk}");
        let mezzanine = walk(StructureKind::Depot, &[(3.5, 2.5, false), (5.1, 3.9, false), (9.3, 3.9, false), (9.3, 6.0, false)]);
        assert!((mezzanine - 3.2).abs() < 0.1, "depot mezzanine: {mezzanine}");
        let roof = walk(StructureKind::Hab, &[(5.4, 6.0, false), (5.4, 3.1, true), (4.2, 3.1, true), (4.2, 1.5, true), (4.2, 0.0, false)]);
        assert!((roof - 3.3).abs() < 0.1, "hab roof: {roof}");
        let roof = walk(StructureKind::Gatehouse, &[(-9.4, 6.0, false), (-9.4, 3.1, true), (-8.2, 3.1, true), (-8.2, 1.5, true), (-8.2, 0.0, false)]);
        assert!((roof - 3.3).abs() < 0.1, "guard room roof: {roof}");
    }

    #[test]
    fn every_building_kind_builds_turned_and_ruined() {
        let kinds = [StructureKind::House, StructureKind::Compound, StructureKind::Hab, StructureKind::Depot, StructureKind::Hangar, StructureKind::Containers, StructureKind::Gatehouse, StructureKind::Mast, StructureKind::Pillbox, StructureKind::Tower, StructureKind::Bunker];
        for kind in kinds {
            for rot in 0..4 {
                for ruined in [false, true] {
                    let mut m = crate::map::parse(crate::map::DEFAULT_MAP_JSON).unwrap();
                    m.crates.count = 0;
                    m.structures = vec![crate::map::StructureJson { kind, x: 45.0, z: 140.0, seed: 3, rot, ruined, ..default() }];
                    let (blocks, holes) = build(&m, crate::terrain::grid());
                    assert!(!blocks.is_empty(), "{kind}");
                    assert!(ruined || matches!(kind, StructureKind::Tower | StructureKind::Bunker | StructureKind::Compound | StructureKind::Containers | StructureKind::Mast) || !holes.is_empty(), "{kind} has no openings");
                    let (w, d) = m.structures[0].extent();
                    // (The tower's and bunker's steps stick out on one side.)
                    for b in blocks.iter().filter(|_| !matches!(kind, StructureKind::Tower | StructureKind::Bunker)) {
                        let a = b.aabb();
                        assert!(a.min.x > 45.0 - w / 2.0 - 4.0 && a.max.x < 45.0 + w / 2.0 + 4.0, "{kind} rot {rot}: {a:?} outside {w} x {d}");
                        assert!(a.min.z > 140.0 - d / 2.0 - 4.0 && a.max.z < 140.0 + d / 2.0 + 4.0, "{kind} rot {rot}: {a:?} outside {w} x {d}");
                    }
                }
            }
        }
    }

    /// On a point-symmetric map every block has its mirror image: turned half round, Cobalt's
    /// side is exactly Ember's (doors, stairs, broken walls, rocks and crates included).
    #[test]
    fn the_level_is_point_symmetric() {
        let m = crate::map::map();
        assert_eq!(m.terrain.symmetry, crate::map::Symmetry::Point);
        let key = |c: Vec3, h: Vec3, p: u8| ((c.x * 10.0).round() as i32, (c.y * 10.0).round() as i32, (c.z * 10.0).round() as i32, (h.x * 10.0).round() as i32, (h.y * 10.0).round() as i32, (h.z * 10.0).round() as i32, p);
        let blocks = blocks();
        let all: std::collections::HashSet<_> = blocks.iter().map(|b| key(b.center, b.half_size, b.palette)).collect();
        // (Except what's in the middle, which both sides share: C's house and compound.)
        let middle = m.structures.iter().filter(|s| s.x == 0.0 && s.z == 0.0).map(|s| s.size().0.hypot(s.size().1) / 2.0 + 1.0).fold(0.0, f32::max);
        let missing: Vec<_> = blocks
            .iter()
            .filter(|b| b.center.with_y(0.0).length() > middle)
            .filter(|b| {
                let c = Vec3::new(-b.center.x, b.center.y, -b.center.z);
                // (Allow for rounding at the 10 cm grid.)
                !(-1..=1).any(|dy| {
                    let k = key(c, b.half_size, b.palette);
                    all.contains(&(k.0, k.1 + dy, k.2, k.3, k.4, k.5, k.6))
                })
            })
            .map(|b| (b.center, b.half_size, b.palette))
            .collect();
        assert!(missing.is_empty(), "{} blocks have no mirror image, e.g. {:?}", missing.len(), &missing[..missing.len().min(5)]);
    }

    #[test]
    fn spawns_face_the_middle() {
        for pos in [Vec3::new(-160.0, 3.0, 0.0), Vec3::new(160.0, 0.0, 0.0), Vec3::new(20.0, 0.0, -90.0)] {
            let dir = look_direction(&Look { yaw: yaw_towards_center(pos), pitch: 0.0 });
            let to_middle = (-pos).with_y(0.0).normalize();
            assert!(dir.dot(to_middle) > 0.99, "{pos} faces {dir}");
        }
    }
}

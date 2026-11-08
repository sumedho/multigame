//! The level's solid blocks: the map's structures (tower, bunkers, walls) placed on the terrain,
//! plus crates scattered for cover. Built deterministically from the map file, so the client and
//! server agree on it without sending any level data.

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

/// The blocks for any map and its terrain.
pub fn build_blocks(m: &crate::map::MapDef, grid: &crate::terrain::Grid) -> Vec<Block> {
    let mut out = Vec::new();
    for s in &m.structures {
        let g = grid.height(s.x, s.z);
        let start = out.len();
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
            "house" => house(&mut out, s, g),
            "bridge" => bridge(&mut out, s, grid),
            "compound" => compound(&mut out, s, g),
            other => panic!("unknown structure kind {other:?} in the map"),
        }
        // What can be blown up: walls of all kinds, sandbags, ruins and bridges; not towers,
        // bunkers, rocks, or houses' floors and stairs (so the buildings stay standing).
        for b in &mut out[start..] {
            b.toughness = match s.kind.as_str() {
                "wall" | "ruin" | "compound" | "bridge" => TOUGHNESS,
                "house" if b.palette == PALETTE_HOUSE => TOUGHNESS,
                "sandbags" => SANDBAG_TOUGHNESS,
                _ => 0,
            };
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
        let crate_block =
            Block { toughness: TOUGHNESS, ..on_ground((x - half, z - half), Vec3::splat(size), ground, 4 + (i % 3) as u8) };
        // Keep bases and vehicle spawns clear.
        if crate::conquest::near_objective_in(m, grid, &crate_block.aabb()) {
            continue;
        }
        out.push(crate_block);
    }
    let mut chopped = Vec::with_capacity(out.len() * 2);
    for b in out {
        if b.destructible() { chop(b, &mut chopped) } else { chopped.push(b) }
    }
    chopped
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

/// An axis-aligned box from `min` to `max`.
fn solid(out: &mut Vec<Block>, min: Vec3, max: Vec3, palette: u8) {
    if (max - min).min_element() > 0.01 {
        out.push(Block::new(min, max - min, palette));
    }
}

/// A gap in a wall: centred `at` metres along it, `width` wide, from `bottom` to `top` above the
/// wall's base. (A doorway has bottom 0; a window or firing slot has a sill.)
#[derive(Clone, Copy)]
struct Opening {
    at: f32,
    width: f32,
    bottom: f32,
    top: f32,
}

/// A straight wall from `a0` to `a1` along X (`along_x`) or Z, at `f` on the other axis, from
/// height `y0` to `y1`, with openings cut out.
#[allow(clippy::too_many_arguments)]
fn wall_with_openings(
    out: &mut Vec<Block>,
    along_x: bool,
    a0: f32,
    a1: f32,
    f: f32,
    thick: f32,
    y0: f32,
    y1: f32,
    openings: &[Opening],
    palette: u8,
) {
    let mut push = |s0: f32, s1: f32, b0: f32, b1: f32| {
        let (min, max) = if along_x {
            (Vec3::new(s0, b0, f - thick / 2.0), Vec3::new(s1, b1, f + thick / 2.0))
        } else {
            (Vec3::new(f - thick / 2.0, b0, s0), Vec3::new(f + thick / 2.0, b1, s1))
        };
        solid(out, min, max, palette);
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
        cursor = o1;
    }
    push(cursor, a1, y0, y1);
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
fn house(out: &mut Vec<Block>, s: &crate::map::StructureJson, g: f32) {
    let (w, d) = (if s.w > 0.0 { s.w } else { 14.0 }, if s.d > 0.0 { s.d } else { 10.0 });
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
        let window = |at: f32| Opening { at, width: win_w, bottom: sill(1.0), top: sill(2.2) };
        let door = |at: f32| Opening { at, width: DOOR_WIDTH, bottom: 0.0, top: sill(DOOR_HEIGHT) };
        // X-facing walls (the full depth, so they meet the Z walls at the corners).
        for x in [x0 + t / 2.0, x1 - t / 2.0] {
            let doors: Vec<f32> = if story == 0 { vec![d / 2.0] } else { vec![] };
            let mut ops: Vec<Opening> = doors.iter().map(|&at| door(at)).collect();
            ops.extend(windows(d, spacing, win_w, &doors).into_iter().map(window));
            wall_with_openings(out, false, z0, z1, x, t, y0, y1, &ops, PALETTE_HOUSE);
        }
        // Z-facing walls, between the X walls.
        for (z, has_door) in [(z0 + t / 2.0, south_door), (z1 - t / 2.0, !south_door)] {
            let len = ix1 - ix0;
            // Off-centre door, clear of the stairs that run along the inside of this wall.
            let doors: Vec<f32> = if story == 0 && has_door { vec![len * 0.78] } else { vec![] };
            let mut ops: Vec<Opening> = doors.iter().map(|&at| door(at)).collect();
            ops.extend(windows(len, spacing, win_w, &doors).into_iter().map(window));
            wall_with_openings(out, true, ix0, ix1, z, t, y0, y1, &ops, PALETTE_HOUSE);
        }
    }
    // Roof parapet.
    for x in [x0 + t / 2.0, x1 - t / 2.0] {
        wall_with_openings(out, false, z0, z1, x, t, top, parapet, &[], PALETTE_HOUSE);
    }
    for z in [z0 + t / 2.0, z1 - t / 2.0] {
        wall_with_openings(out, true, ix0, ix1, z, t, top, parapet, &[], PALETTE_HOUSE);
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
        solid(out, Vec3::new(ax, base, n0), Vec3::new(ax + TREAD, g + h, n1), PALETTE_FLOOR);
        let bx = down_x - (k + 1) as f32 * TREAD;
        solid(out, Vec3::new(bx, g + STORY, s0), Vec3::new(bx + TREAD, g + STORY + h, s1), PALETTE_FLOOR);
    }

    // Floors, with stairwells cut out over each flight.
    let slab = |out: &mut Vec<Block>, y: f32, hole_x: (f32, f32), hole_z: (f32, f32)| {
        let (hx0, hx1) = hole_x;
        let (hz0, hz1) = hole_z;
        solid(out, Vec3::new(ix0, y - SLAB, iz0), Vec3::new(ix1, y, hz0), PALETTE_FLOOR);
        solid(out, Vec3::new(ix0, y - SLAB, hz1), Vec3::new(ix1, y, iz1), PALETTE_FLOOR);
        solid(out, Vec3::new(ix0, y - SLAB, hz0), Vec3::new(hx0, y, hz1), PALETTE_FLOOR);
        solid(out, Vec3::new(hx1, y - SLAB, hz0), Vec3::new(ix1, y, hz1), PALETTE_FLOOR);
    };
    // A concrete ground floor (a step's worth above the ground, so the stairs start from it).
    solid(out, Vec3::new(ix0, base, iz0), Vec3::new(ix1, g + 0.02, iz1), PALETTE_FLOOR);
    slab(out, g + STORY, (up_x, up_x + run), (n0, n1));
    slab(out, top, (down_x - run, down_x), (s0, s1));
}

/// A wall round a `w` x `d` yard (height `h`, default 2.6): a gate in the middle of each side,
/// chest-high firing slots along it, and a couple of collapsed stretches low enough to vault.
fn compound(out: &mut Vec<Block>, s: &crate::map::StructureJson, g: f32) {
    const THICK: f32 = 0.5;
    const GATE: f32 = 3.5;
    const PIECE: f32 = 2.8;
    let (w, d) = (if s.w > 0.0 { s.w } else { 30.0 }, if s.d > 0.0 { s.d } else { 26.0 });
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
        let mut ops = vec![Opening { at: len / 2.0, width: GATE, bottom: 0.0, top: h + lift + 1.0 }];
        let mut at = PIECE;
        while at < len - 1.0 {
            if (at - len / 2.0).abs() > GATE / 2.0 + 0.8 {
                ops.push(Opening { at, width: 0.5, bottom: lift + 1.15, top: lift + 1.7 });
            }
            at += PIECE;
        }
        // Knock a stretch down to vaulting height now and then.
        if next() < 0.5 {
            let at = if next() < 0.5 { len * 0.22 } else { len * 0.78 };
            ops.retain(|o| (o.at - at).abs() > 2.5);
            ops.push(Opening { at, width: 3.0, bottom: lift + 0.9, top: h + lift + 1.0 });
        }
        wall_with_openings(out, along_x, a0, a1, f, THICK, base, g + h, &ops, PALETTE_COMPOUND);
    }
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

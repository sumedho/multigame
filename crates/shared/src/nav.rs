//! Navigation: how to get about the level on foot (and in a hover vehicle), for bots and for the
//! map checks in the tests.
//!
//! - [`NavGrid`]: a 1 m grid of the places you can stand (the ground, floors, roofs, catwalks,
//!   steps, crates: any block top with room above it for a body), linked to the neighbouring
//!   cells' places you can walk, step (up to [`STEP_UP`]), jump (up to [`JUMP_UP`]) or drop to.
//!   Built once from the intact level.
//! - [`Field`]: a flow field over it: the cost to a goal from every place, so any number of bots
//!   heading for the same point follow it for the price of one search. A field can add a cost per
//!   place, which is how "covered" approaches (out of sight of the objective) are made.
//! - [`NavGrid::path`]: an A* search, for one-off trips (to a post, a vehicle, a crate).
//! - [`BlockIndex`]: the level's blocks bucketed by 4 m tile, for quick overlap and line-of-sight
//!   tests (used for cover, posts and exposure).
//! - [`VehicleNav`]: a coarse grid of where a tank-sized hover vehicle fits, with a flow field
//!   to each control point.
//! - Cover spots and defensive posts (Killzone-style weighted scoring of positions).
//!
//! The grid ignores rubble: blown-out walls only open new ways, and bots following the old ones
//! still get there. (Bridge decks that are gone are handled by [`FieldSet::build`].)

use crate::conquest::Team;
use crate::level::{Aabb, Block, Rubble};
use crate::movement::STEP_UP;
use bevy::prelude::*;
use std::collections::BinaryHeap;
use std::sync::OnceLock;

/// Grid spacing.
pub const CELL: f32 = 1.0;
/// The highest ledge a jump gets you onto (a jump reaches ~1.28 m).
pub const JUMP_UP: f32 = 1.2;
/// The furthest drop a bot will take.
const DROP: f32 = 6.0;
/// Half the width of the body we check for room (a little less than a player's 0.4, so 0.8 m
/// gaps and doorways count).
const BODY: f32 = 0.3;
/// A player's real half-width (`movement::PLAYER_HALF_EXTENTS`), which places are nudged to fit.
const PLAYER: f32 = 0.42;
const HEAD: f32 = 1.75;
/// A block top only counts as somewhere to stand if it's at least this wide (both ways), so
/// railings, sills, parapets and wall tops don't.
const MIN_SUPPORT: f32 = 0.35;
/// Extra cost of a cell of deep water: only crossed if there's no other way.
const WATER_COST: f32 = 40.0;
const NONE: u32 = u32::MAX;

// ---------------------------------------------------------------------------------------------
// Blocks by tile
// ---------------------------------------------------------------------------------------------

const TILE: f32 = 4.0;

/// The level's blocks bucketed by 4 m tile.
pub struct BlockIndex {
    origin: f32,
    n: usize,
    tiles: Vec<Vec<u32>>,
    pub boxes: Vec<Aabb>,
}

impl BlockIndex {
    pub fn new(blocks: &[Block]) -> Self {
        let half = crate::map::arena_half() + 8.0;
        let n = (2.0 * half / TILE).ceil() as usize;
        let mut index = Self { origin: -half, n, tiles: vec![Vec::new(); n * n], boxes: blocks.iter().map(Block::aabb).collect() };
        for (i, a) in index.boxes.clone().iter().enumerate() {
            let (x0, x1, z0, z1) = (index.tile(a.min.x), index.tile(a.max.x), index.tile(a.min.z), index.tile(a.max.z));
            for tx in x0..=x1 {
                for tz in z0..=z1 {
                    index.tiles[tx * n + tz].push(i as u32);
                }
            }
        }
        index
    }

    fn tile(&self, v: f32) -> usize {
        (((v - self.origin) / TILE).max(0.0) as usize).min(self.n - 1)
    }

    /// Indices of blocks in the tiles under the box from `min` to `max` (x, z); a block in several
    /// tiles comes up more than once.
    pub fn near(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = u32> + '_ {
        let (x0, x1, z0, z1) = (self.tile(min.x), self.tile(max.x), self.tile(min.y), self.tile(max.y));
        (x0..=x1).flat_map(move |tx| (z0..=z1).flat_map(move |tz| self.tiles[tx * self.n + tz].iter().copied()))
    }

    /// Whether `a` overlaps any block (except those `skip` says to ignore: destroyed ones).
    pub fn overlaps(&self, a: &Aabb, skip: impl Fn(u32) -> bool) -> bool {
        self.near(a.min.xz(), a.max.xz()).any(|i| !skip(i) && self.boxes[i as usize].intersects(a))
    }

    /// Whether the segment `a -> b` misses every block (not checking the ground).
    pub fn ray_clear(&self, a: Vec3, b: Vec3) -> bool {
        let len = (b - a).xz().length();
        let steps = (len / (TILE * 0.5)).ceil().max(1.0) as usize;
        let mut seen: Vec<(usize, usize)> = Vec::with_capacity(steps + 2);
        for s in 0..=steps {
            let p = a.lerp(b, s as f32 / steps as f32);
            for (dx, dz) in [(0.0, 0.0), (0.5, 0.5), (-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5)] {
                let t = (self.tile(p.x + dx), self.tile(p.z + dz));
                if !seen.contains(&t) {
                    seen.push(t);
                }
            }
        }
        seen.iter().all(|(tx, tz)| self.tiles[tx * self.n + tz].iter().all(|&i| self.boxes[i as usize].segment_hit(a, b).is_none()))
    }

    /// Whether you can see from `a` to `b`: no block or ground in the way.
    pub fn line_clear(&self, a: Vec3, b: Vec3) -> bool {
        crate::terrain::grid().segment_hit_surface(a, b).is_none() && self.ray_clear(a, b)
    }
}

/// The intact level's blocks, indexed.
pub fn block_index() -> &'static BlockIndex {
    static I: OnceLock<BlockIndex> = OnceLock::new();
    I.get_or_init(|| BlockIndex::new(crate::movement::level_blocks()))
}

// ---------------------------------------------------------------------------------------------
// The walking grid
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub pos: Vec3,
    /// The level block it stands on (`u32::MAX`: the ground).
    pub block: u32,
    /// Deep water (you'd be swimming).
    pub water: bool,
    /// A tight spot (a doorway, a gap): a player only fits right here, so aim for it exactly
    /// rather than cutting the corner past it.
    pub narrow: bool,
}

impl Node {
    pub fn on_ground(&self) -> bool {
        self.block == NONE
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    to: u32,
    cost: f32,
    /// Needs a jump (up onto something more than a step high).
    jump: bool,
}

pub struct NavGrid {
    origin: f32,
    n: usize,
    /// Nodes of cell `c` are `cell_start[c]..cell_start[c + 1]`.
    cell_start: Vec<u32>,
    pub nodes: Vec<Node>,
    edge_start: Vec<u32>,
    edges: Vec<Edge>,
    /// Edges into each node (for flow fields, which search backwards from the goal).
    in_start: Vec<u32>,
    ins: Vec<(u32, f32)>,
}

/// Whether a player can walk straight from `a` to `b` (feet positions) without brushing a block:
/// a body-sized box swept along the way, from above step height to head height.
pub fn walk_clear(a: Vec3, b: Vec3) -> bool {
    let index = block_index();
    let steps = ((b - a).xz().length() / 0.4).ceil().max(1.0) as usize;
    (0..=steps).all(|s| {
        let p = a.lerp(b, s as f32 / steps as f32);
        let r = BODY + 0.08;
        let body = Aabb { min: Vec3::new(p.x - r, p.y + STEP_UP + 0.05, p.z - r), max: Vec3::new(p.x + r, p.y + HEAD, p.z + r) };
        !index.overlaps(&body, |_| false)
    })
}

/// The intact level's walking grid.
pub fn nav() -> &'static NavGrid {
    static N: OnceLock<NavGrid> = OnceLock::new();
    N.get_or_init(|| NavGrid::build(crate::movement::level_blocks(), block_index()))
}

impl NavGrid {
    pub fn build(blocks: &[Block], index: &BlockIndex) -> Self {
        let half = crate::map::arena_half();
        let origin = -half;
        let n = (2.0 * half / CELL).ceil() as usize;
        let grid = crate::terrain::grid();
        let centre = |i: usize| origin + (i as f32 + 0.5) * CELL;
        // Room for a body: from knee height up (anything lower you just step up onto, like a
        // stair's next tread).
        let room = |x: f32, y: f32, z: f32| {
            let body = Aabb { min: Vec3::new(x - BODY, y + STEP_UP + 0.05, z - BODY), max: Vec3::new(x + BODY, y + HEAD, z + BODY) };
            !index.overlaps(&body, |_| false)
        };

        // Places to stand in each cell.
        let mut cell_start = Vec::with_capacity(n * n + 1);
        let mut nodes = Vec::new();
        for ix in 0..n {
            for iz in 0..n {
                cell_start.push(nodes.len() as u32);
                let (x, z) = (centre(ix), centre(iz));
                let g = grid.height(x, z);
                let mut tops: Vec<(f32, u32)> = vec![(g, NONE)];
                let p = Vec2::new(x, z);
                for i in index.near(p, p) {
                    let a = &index.boxes[i as usize];
                    let b = &blocks[i as usize];
                    if x >= a.min.x && x <= a.max.x && z >= a.min.z && z <= a.max.z && a.max.y > g + 0.05
                        && b.half_size.x >= MIN_SUPPORT / 2.0 && b.half_size.z >= MIN_SUPPORT / 2.0
                        && !tops.iter().any(|(y, _)| (y - a.max.y).abs() < 0.05)
                    {
                        tops.push((a.max.y, i));
                    }
                }
                tops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let water_top = grid.water_level(x, z).filter(|_| grid.water_depth(x, z) > crate::terrain::SWIM_DEPTH);
                for (y, block) in tops {
                    // Where in the cell a whole player fits (nudged off the middle if need be: a
                    // doorway's middle is often on a cell's edge), or failing that a slimmer body
                    // in the middle (a tight spot).
                    // (In deep water the body is up where a swimmer floats, not on the bed: a
                    // bridge deck just above the surface has no room under it, though there's
                    // plenty above the bed. Bots sent under one bobbed against its edge.)
                    let body_y = if block == NONE { water_top.map_or(y, |w| y.max(w - crate::movement::FLOAT_DEPTH)) } else { y };
                    let fits = |ox: f32, oz: f32| {
                        let (px, pz) = (x + ox, z + oz);
                        let body = Aabb {
                            min: Vec3::new(px - PLAYER, body_y + STEP_UP + 0.05, pz - PLAYER),
                            max: Vec3::new(px + PLAYER, body_y + HEAD, pz + PLAYER),
                        };
                        let y_here = if block == NONE { grid.height(px, pz) } else { y };
                        (!index.overlaps(&body, |_| false)).then_some(Vec3::new(px, y_here, pz))
                    };
                    const NUDGES: [(f32, f32); 9] =
                        [(0.0, 0.0), (0.0, 0.3), (0.0, -0.3), (0.3, 0.0), (-0.3, 0.0), (0.3, 0.3), (-0.3, -0.3), (0.3, -0.3), (-0.3, 0.3)];
                    let at = NUDGES.iter().find_map(|&(ox, oz)| fits(ox, oz)).or_else(|| room(x, body_y, z).then_some(Vec3::new(x, y, z)));
                    if let Some(pos) = at {
                        let water = block == NONE && water_top.is_some();
                        let narrow = fits(0.0, 0.0).is_none();
                        nodes.push(Node { pos, block, water, narrow });
                    }
                }
            }
        }
        cell_start.push(nodes.len() as u32);

        // Links to the neighbouring cells.
        let mut edge_start = Vec::with_capacity(nodes.len() + 1);
        let mut edges = Vec::new();
        for ix in 0..n {
            for iz in 0..n {
                let c = ix * n + iz;
                for u in cell_start[c]..cell_start[c + 1] {
                    edge_start.push(edges.len() as u32);
                    let a = nodes[u as usize];
                    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (-1, 1), (1, -1), (1, 1)] {
                        let (jx, jz) = (ix as isize + dx, iz as isize + dz);
                        if jx < 0 || jz < 0 || jx >= n as isize || jz >= n as isize {
                            continue;
                        }
                        let d = jx as usize * n + jz as usize;
                        for v in cell_start[d]..cell_start[d + 1] {
                            let b = nodes[v as usize];
                            let dy = b.pos.y - a.pos.y;
                            // Ground to ground follows the slope; onto anything else it's a step,
                            // a jump or a drop.
                            let slope = a.on_ground() && b.on_ground();
                            let jump = !slope && dy > STEP_UP;
                            // (No jumping out of deep water: swimmers float.)
                            if !slope && (dy > JUMP_UP || dy < -DROP) || (jump && a.water) {
                                continue;
                            }
                            // Room to get across: a body swept from one to the other, at the
                            // higher of the two (on a slope, the ground halfway), so a railing or
                            // a wall between them blocks it.
                            let mid = (a.pos + b.pos) / 2.0;
                            let y = if slope { grid.height(mid.x, mid.z) } else { a.pos.y.max(b.pos.y) };
                            // (Swimming across: as high as the body floats.)
                            let y = if a.water || b.water {
                                grid.water_level(mid.x, mid.z).map_or(y, |w| y.max(w - crate::movement::FLOAT_DEPTH))
                            } else {
                                y
                            };
                            let swept = Aabb {
                                min: Vec3::new(a.pos.x.min(b.pos.x) - BODY, y + STEP_UP + 0.05, a.pos.z.min(b.pos.z) - BODY),
                                max: Vec3::new(a.pos.x.max(b.pos.x) + BODY, y + HEAD, a.pos.z.max(b.pos.z) + BODY),
                            };
                            if index.overlaps(&swept, |_| false) {
                                continue;
                            }
                            let flat = if dx != 0 && dz != 0 { 1.414 } else { 1.0 } * CELL;
                            let cost = flat * if b.water { WATER_COST } else { 1.0 } + if jump { 1.5 } else { 0.0 } + (-dy).max(0.0) * 0.3;
                            edges.push(Edge { to: v, cost, jump });
                        }
                    }
                }
            }
        }
        edge_start.push(edges.len() as u32);

        // And the same links backwards.
        let mut counts = vec![0u32; nodes.len() + 1];
        for e in &edges {
            counts[e.to as usize + 1] += 1;
        }
        for i in 1..counts.len() {
            counts[i] += counts[i - 1];
        }
        let in_start = counts.clone();
        let mut fill = counts;
        let mut ins = vec![(0u32, 0.0f32); edges.len()];
        for u in 0..nodes.len() {
            for e in &edges[edge_start[u] as usize..edge_start[u + 1] as usize] {
                let slot = &mut fill[e.to as usize];
                ins[*slot as usize] = (u as u32, e.cost);
                *slot += 1;
            }
        }
        Self { origin, n, cell_start, nodes, edge_start, edges, in_start, ins }
    }

    fn cell(&self, x: f32, z: f32) -> Option<usize> {
        let (ix, iz) = (((x - self.origin) / CELL).floor(), ((z - self.origin) / CELL).floor());
        (ix >= 0.0 && iz >= 0.0 && (ix as usize) < self.n && (iz as usize) < self.n).then(|| ix as usize * self.n + iz as usize)
    }

    /// The place someone at `feet` is standing on (or the nearest one about them).
    pub fn node_at(&self, feet: Vec3) -> Option<u32> {
        let best_in = |c: usize| {
            (self.cell_start[c]..self.cell_start[c + 1])
                .filter(|&i| self.nodes[i as usize].pos.y <= feet.y + 0.7)
                .max_by(|&a, &b| self.nodes[a as usize].pos.y.total_cmp(&self.nodes[b as usize].pos.y))
        };
        let c = self.cell(feet.x, feet.z)?;
        if let Some(i) = best_in(c) {
            return Some(i);
        }
        // In a wall or a gap the grid doesn't fit: the nearest place in the cells round about.
        let (ix, iz) = ((c / self.n) as isize, (c % self.n) as isize);
        let mut best: Option<(f32, u32)> = None;
        for dx in -2isize..=2 {
            for dz in -2isize..=2 {
                let (jx, jz) = (ix + dx, iz + dz);
                if jx < 0 || jz < 0 || jx >= self.n as isize || jz >= self.n as isize {
                    continue;
                }
                for i in self.cell_start[jx as usize * self.n + jz as usize]..self.cell_start[jx as usize * self.n + jz as usize + 1] {
                    let d = self.nodes[i as usize].pos.distance(feet);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, i));
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }

    fn out(&self, u: u32) -> &[Edge] {
        &self.edges[self.edge_start[u as usize] as usize..self.edge_start[u as usize + 1] as usize]
    }

    /// The places within `radius` of `at` (on the level, any height), e.g. a control point's zone.
    pub fn nodes_near(&self, at: Vec3, radius: f32) -> Vec<u32> {
        let mut out = Vec::new();
        let r = (radius / CELL).ceil() as isize;
        let Some(c) = self.cell(at.x, at.z) else {
            return out;
        };
        let (ix, iz) = ((c / self.n) as isize, (c % self.n) as isize);
        for dx in -r..=r {
            for dz in -r..=r {
                let (jx, jz) = (ix + dx, iz + dz);
                if jx < 0 || jz < 0 || jx >= self.n as isize || jz >= self.n as isize {
                    continue;
                }
                let c = jx as usize * self.n + jz as usize;
                for i in self.cell_start[c]..self.cell_start[c + 1] {
                    if (self.nodes[i as usize].pos - at).xz().length() <= radius {
                        out.push(i);
                    }
                }
            }
        }
        out
    }

    /// A flow field towards `goals`, with `extra` added for passing through each place, leaving
    /// out places for which `gone` says yes (on a destroyed block).
    pub fn field(&self, goals: &[u32], extra: Option<&'static [f32]>, gone: impl Fn(u32) -> bool) -> Field {
        let mut dist = vec![f32::INFINITY; self.nodes.len()];
        let mut heap = BinaryHeap::new();
        for &g in goals {
            if !gone(g) {
                dist[g as usize] = 0.0;
                heap.push(std::cmp::Reverse((0u32, g)));
            }
        }
        while let Some(std::cmp::Reverse((dq, v))) = heap.pop() {
            // (The heap orders by a rounded cost; the exact one is in `dist`.)
            if dq > (dist[v as usize] * 64.0) as u32 {
                continue;
            }
            let d = dist[v as usize];
            let add = extra.map_or(0.0, |e| e[v as usize]);
            for &(u, cost) in &self.ins[self.in_start[v as usize] as usize..self.in_start[v as usize + 1] as usize] {
                if gone(u) {
                    continue;
                }
                let nd = d + cost + add;
                if nd < dist[u as usize] {
                    dist[u as usize] = nd;
                    heap.push(std::cmp::Reverse(((nd * 64.0) as u32, u)));
                }
            }
        }
        Field { dist, extra }
    }

    /// The best next place from `u` along `field`, and whether getting there takes a jump.
    pub fn step(&self, field: &Field, u: u32) -> Option<(u32, bool)> {
        self.out(u)
            .iter()
            .filter(|e| field.dist[e.to as usize].is_finite())
            .map(|e| (e.cost + field.extra.map_or(0.0, |x| x[e.to as usize]) + field.dist[e.to as usize], e))
            .filter(|(d, _)| *d < field.dist[u as usize] + 0.01 || field.dist[u as usize].is_infinite())
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| (e.to, e.jump))
    }

    /// Somewhere a few steps along `field` from `feet` to aim for (the last place before a jump,
    /// if there's one on the way, with `true` to say jump), or `None` off the grid or with no way
    /// there.
    pub fn waypoint(&self, field: &Field, feet: Vec3, ahead: usize) -> Option<(Vec3, bool)> {
        let mut u = self.node_at(feet)?;
        if field.dist[u as usize] == 0.0 {
            return Some((self.nodes[u as usize].pos, false));
        }
        for i in 0..ahead {
            let (v, jump) = self.step(field, u)?;
            if jump {
                // Jump on the first step; otherwise go to the foot of it first.
                return Some((self.nodes[if i == 0 { v } else { u } as usize].pos, i == 0));
            }
            // Not cutting a corner: only further on if the straight way there is clear (a bridge
            // railing's end once had bots sliding along it for half a minute).
            if i > 0 && !walk_clear(feet, self.nodes[v as usize].pos) {
                break;
            }
            u = v;
            // Through a doorway: aim for it, not past it.
            if field.dist[u as usize] == 0.0 || self.nodes[u as usize].narrow {
                break;
            }
        }
        Some((self.nodes[u as usize].pos, false))
    }

    /// The cheapest way from place `from` to place `to` (A*), searching at most `budget` places.
    pub fn path(&self, from: u32, to: u32, budget: usize) -> Option<Vec<u32>> {
        let goal = self.nodes[to as usize].pos;
        let h = |i: u32| (self.nodes[i as usize].pos - goal).xz().length();
        let mut cost: std::collections::HashMap<u32, (f32, u32)> = std::collections::HashMap::new();
        let mut heap = BinaryHeap::new();
        cost.insert(from, (0.0, NONE));
        heap.push(std::cmp::Reverse(((h(from) * 64.0) as u32, from)));
        let mut expanded = 0;
        while let Some(std::cmp::Reverse((_, u))) = heap.pop() {
            if u == to {
                let mut out = vec![u];
                let mut at = u;
                while let Some(&(_, prev)) = cost.get(&at) {
                    if prev == NONE {
                        break;
                    }
                    out.push(prev);
                    at = prev;
                }
                out.reverse();
                return Some(out);
            }
            expanded += 1;
            if expanded > budget {
                return None;
            }
            let g = cost[&u].0;
            for e in self.out(u) {
                let ng = g + e.cost;
                if cost.get(&e.to).is_none_or(|(c, _)| ng < *c) {
                    cost.insert(e.to, (ng, u));
                    heap.push(std::cmp::Reverse((((ng + h(e.to)) * 64.0) as u32, e.to)));
                }
            }
        }
        None
    }

    /// Whether the edge from `u` to `v` needs a jump.
    pub fn is_jump(&self, u: u32, v: u32) -> bool {
        self.out(u).iter().any(|e| e.to == v && e.jump)
    }

    /// Every place you can get to from `from`.
    pub fn reachable(&self, from: u32) -> Vec<bool> {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![from];
        seen[from as usize] = true;
        while let Some(u) = stack.pop() {
            for e in self.out(u) {
                if !seen[e.to as usize] {
                    seen[e.to as usize] = true;
                    stack.push(e.to);
                }
            }
        }
        seen
    }
}

/// A flow field: the cost from each place to the goal (infinite: no way there).
pub struct Field {
    pub dist: Vec<f32>,
    extra: Option<&'static [f32]>,
}

// ---------------------------------------------------------------------------------------------
// Fields to the control points, plain and covered
// ---------------------------------------------------------------------------------------------

/// How much extra a place costs to cross on a covered approach if the objective can see it.
const EXPOSED_COST: f32 = 3.0;
/// How far out from the objective the covered approach cares about being seen.
const COVER_RANGE: f32 = 90.0;

/// For each control point: the plain way there, and a covered one (that keeps out of sight of
/// the point where it can, for flanking).
pub struct FieldSet {
    pub direct: Vec<Field>,
    pub covered: Vec<Field>,
}

impl FieldSet {
    /// With `rubble`: places on destroyed blocks (a bridge deck that's gone) are left out.
    pub fn build(rubble: &Rubble) -> Self {
        let nav = nav();
        let gone = |i: u32| {
            let b = nav.nodes[i as usize].block;
            b != NONE && rubble.is_destroyed(b as usize)
        };
        let points = crate::conquest::points();
        let goals: Vec<Vec<u32>> = points.iter().map(|p| nav.nodes_near(p.pos, 4.0)).collect();
        let direct = goals.iter().map(|g| nav.field(g, None, gone)).collect();
        let covered = goals.iter().zip(exposure()).map(|(g, extra)| nav.field(g, Some(extra), gone)).collect();
        Self { direct, covered }
    }
}

/// For each control point, the extra cost of passing through each place on a covered approach.
/// Worked out once, from the intact level: it's the slow part of a [`FieldSet`], and what's been
/// destroyed doesn't come into it.
fn exposure() -> &'static [Vec<f32>] {
    static E: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    E.get_or_init(|| {
        let cost = |p: &crate::conquest::PointDef, n: Vec3| {
            let d = (n - p.pos).xz().length();
            let seen = (12.0..=COVER_RANGE).contains(&d) && block_index().line_clear(p.pos + Vec3::Y * 1.7, n + Vec3::Y * 1.2);
            if seen { EXPOSED_COST } else { 0.0 }
        };
        crate::conquest::points().iter().map(|p| nav().nodes.iter().map(|n| cost(p, n.pos)).collect()).collect()
    })
}

/// The fields for the intact level.
pub fn fields() -> &'static FieldSet {
    static F: OnceLock<FieldSet> = OnceLock::new();
    F.get_or_init(|| FieldSet::build(&crate::level::NO_RUBBLE))
}

// ---------------------------------------------------------------------------------------------
// Cover and posts
// ---------------------------------------------------------------------------------------------

/// Places with something chest-high or taller right beside them (sandbags, sills, walls,
/// crates, rocks): somewhere to fight from. Bucketed by 8 m tile.
pub struct CoverSpots {
    origin: f32,
    n: usize,
    tiles: Vec<Vec<u32>>,
}

const COVER_TILE: f32 = 8.0;

pub fn cover() -> &'static CoverSpots {
    static C: OnceLock<CoverSpots> = OnceLock::new();
    C.get_or_init(|| {
        let nav = nav();
        let half = crate::map::arena_half();
        let n = (2.0 * half / COVER_TILE).ceil() as usize;
        let mut spots = CoverSpots { origin: -half, n, tiles: vec![Vec::new(); n * n] };
        for (i, node) in nav.nodes.iter().enumerate() {
            if node.water {
                continue;
            }
            let p = node.pos;
            let around = Aabb { min: Vec3::new(p.x - 1.0, p.y + 0.4, p.z - 1.0), max: Vec3::new(p.x + 1.0, p.y + 1.0, p.z + 1.0) };
            if block_index().overlaps(&around, |_| false) {
                let t = spots.tile(p.x) * n + spots.tile(p.z);
                spots.tiles[t].push(i as u32);
            }
        }
        spots
    })
}

impl CoverSpots {
    fn tile(&self, v: f32) -> usize {
        (((v - self.origin) / COVER_TILE).max(0.0) as usize).min(self.n - 1)
    }

    /// Cover spots within `radius` of `at`.
    pub fn near(&self, at: Vec3, radius: f32) -> Vec<u32> {
        let nav = nav();
        let (x0, x1, z0, z1) = (self.tile(at.x - radius), self.tile(at.x + radius), self.tile(at.z - radius), self.tile(at.z + radius));
        (x0..=x1)
            .flat_map(|tx| (z0..=z1).map(move |tz| (tx, tz)))
            .flat_map(|(tx, tz)| self.tiles[tx * self.n + tz].iter().copied())
            .filter(|&i| nav.nodes[i as usize].pos.distance(at) <= radius)
            .collect()
    }
}

/// Whether a body standing at `spot` is shielded below the chest from `threat` (an eye) but can
/// see it over the top: a firing position against it.
pub fn covered_from(spot: Vec3, threat: Vec3) -> bool {
    let index = block_index();
    !index.line_clear(threat, spot + Vec3::Y * 0.9) && index.line_clear(threat, spot + Vec3::Y * 1.6)
}

/// Positions for `team`'s defenders of control point `point`, best first: places within 35 m
/// that see the middle of the point, are shielded from the way the enemy comes (from their base),
/// and are up high or under a roof, scored as a weighted sum (Killzone's position evaluation).
/// Only places they can walk to: the top of a pillbox looks ideal, but there's no way up.
pub fn posts(point: usize, team: Team) -> &'static [Vec3] {
    static P: OnceLock<Vec<[Vec<Vec3>; 2]>> = OnceLock::new();
    let all = P.get_or_init(|| {
        let points = crate::conquest::points();
        let nav = nav();
        let reachable = [Team::Cobalt, Team::Ember].map(|t| {
            let base = nav.node_at(points[crate::conquest::home_point(t)].pos);
            base.map_or_else(|| vec![true; nav.nodes.len()], |b| nav.reachable(b))
        });
        (0..points.len())
            .map(|i| {
                [Team::Cobalt, Team::Ember].map(|t| if points[i].home.is_some() { Vec::new() } else { pick_posts(i, t, &reachable[t.index()]) })
            })
            .collect()
    });
    &all[point][team.index()]
}

fn pick_posts(point: usize, team: Team, reachable: &[bool]) -> Vec<Vec3> {
    let nav = nav();
    let index = block_index();
    let points = crate::conquest::points();
    let p = points[point].pos;
    let enemy_home = points[crate::conquest::home_point(team.other())].pos;
    let towards = (enemy_home - p).with_y(0.0).normalize_or(Vec3::X);
    let source = p + towards * 40.0;
    let threat = source.with_y(crate::terrain::height(source.x, source.z) + 1.6);
    let objective = p + Vec3::Y * 1.0;
    let mut scored: Vec<(f32, Vec3)> = nav
        .nodes_near(p, 35.0)
        .into_iter()
        .filter_map(|i| {
            let n = nav.nodes[i as usize];
            if n.water || !reachable[i as usize] {
                return None;
            }
            let eye = n.pos + Vec3::Y * 1.6;
            if !index.line_clear(eye, objective) {
                return None;
            }
            let mut score = 0.0;
            if covered_from(n.pos, threat) {
                score += 20.0;
            }
            if index.line_clear(eye, threat) {
                score += 6.0;
            }
            let roof = Aabb { min: n.pos + Vec3::new(-0.2, 2.0, -0.2), max: n.pos + Vec3::new(0.2, 5.0, 0.2) };
            if index.overlaps(&roof, |_| false) {
                score += 5.0;
            }
            score += (n.pos.y - p.y).clamp(0.0, 6.0) * 2.0;
            score -= (n.pos - p).xz().length() * 0.2;
            Some((score, n.pos))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Vec3> = Vec::new();
    for (_, at) in scored {
        if out.iter().all(|o| o.distance(at) > 4.0) {
            out.push(at);
            if out.len() == 6 {
                break;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Hover vehicles
// ---------------------------------------------------------------------------------------------

const VCELL: f32 = 2.0;
/// How far round a cell must be clear for a tank (its half-length, a little less: it turns).
const VCLEAR: f32 = 2.2;

/// Where a tank-sized hover vehicle fits (water's fine: they hover), and a flow field to each
/// control point.
pub struct VehicleNav {
    origin: f32,
    n: usize,
    fields: Vec<Vec<f32>>,
}

pub fn vehicle_nav() -> &'static VehicleNav {
    static V: OnceLock<VehicleNav> = OnceLock::new();
    V.get_or_init(VehicleNav::build)
}

impl VehicleNav {
    fn build() -> Self {
        let half = crate::map::arena_half();
        let origin = -half;
        let n = (2.0 * half / VCELL).ceil() as usize;
        let index = block_index();
        let grid = crate::terrain::grid();
        let centre = |i: usize| origin + (i as f32 + 0.5) * VCELL;
        let open: Vec<bool> = (0..n * n)
            .map(|c| {
                let (x, z) = (centre(c / n), centre(c % n));
                let g = grid.height(x, z).max(grid.water_level(x, z).unwrap_or(f32::MIN));
                let body = Aabb { min: Vec3::new(x - VCLEAR, g + 0.6, z - VCLEAR), max: Vec3::new(x + VCLEAR, g + 2.5, z + VCLEAR) };
                // (Bridge decks are fine to drive over: their tops are at ground level.)
                !index.overlaps(&body, |_| false)
            })
            .collect();
        let cell = |p: Vec3| (((p.x - origin) / VCELL).max(0.0) as usize).min(n - 1) * n + (((p.z - origin) / VCELL).max(0.0) as usize).min(n - 1);
        // Keeping clear: a cell next to something solid costs more to cross (a tank's 6 m long,
        // and a route that grazes a corner gets it caught on it while turning), and so does
        // steep ground.
        let crowded: Vec<f32> = (0..n * n)
            .map(|c| {
                let (ix, iz) = ((c / n) as isize, (c % n) as isize);
                let mut near = 3;
                for dx in -2isize..=2 {
                    for dz in -2isize..=2 {
                        let (jx, jz) = (ix + dx, iz + dz);
                        if jx >= 0 && jz >= 0 && jx < n as isize && jz < n as isize && !open[jx as usize * n + jz as usize] {
                            near = near.min(dx.abs().max(dz.abs()));
                        }
                    }
                }
                match near {
                    1 => 3.0,
                    2 => 1.5,
                    _ => 0.0,
                }
            })
            .collect();
        let ground = |c: usize| grid.height(centre(c / n), centre(c % n));
        let fields = crate::conquest::points()
            .iter()
            .map(|p| {
                // To the open ground round the point (its middle is usually inside a compound or
                // a house, where a vehicle doesn't fit): every open cell within 25 m of its edge.
                let mut dist = vec![f32::INFINITY; n * n];
                let mut heap = BinaryHeap::new();
                let reach = p.radius + 25.0;
                for c in 0..n * n {
                    let at = Vec3::new(centre(c / n), 0.0, centre(c % n));
                    if open[c] && (at - p.pos).xz().length() <= reach {
                        dist[c] = 0.0;
                        heap.push(std::cmp::Reverse((0u32, c)));
                    }
                }
                let s = cell(p.pos);
                while let Some(std::cmp::Reverse((dq, i))) = heap.pop() {
                    if dq > (dist[i] * 64.0) as u32 {
                        continue;
                    }
                    let d = dist[i];
                    let (ix, iz) = ((i / n) as isize, (i % n) as isize);
                    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (-1, 1), (1, -1), (1, 1)] {
                        let (jx, jz) = (ix + dx, iz + dz);
                        if jx < 0 || jz < 0 || jx >= n as isize || jz >= n as isize {
                            continue;
                        }
                        let j = jx as usize * n + jz as usize;
                        // (A point's own cell is always reachable: it's where they're going.)
                        if !open[j] && j != s {
                            continue;
                        }
                        let run = if dx != 0 && dz != 0 { 1.414 } else { 1.0 } * VCELL;
                        let slope = (ground(i) - ground(j)).abs() / run;
                        let nd = d + run * (1.0 + crowded[j] + 4.0 * (slope - 0.3).max(0.0));
                        if nd < dist[j] {
                            dist[j] = nd;
                            heap.push(std::cmp::Reverse(((nd * 64.0) as u32, j)));
                        }
                    }
                }
                dist
            })
            .collect();
        Self { origin, n, fields }
    }

    /// Is `pos` on the open ground round control point `point` (as near as a vehicle can drive)?
    pub fn at_point(&self, point: usize, pos: Vec3) -> bool {
        let Some(field) = self.fields.get(point) else { return false };
        let index = |v: f32| (((v - self.origin) / VCELL).max(0.0) as usize).min(self.n - 1);
        field[index(pos.x) * self.n + index(pos.z)] == 0.0
    }

    /// Somewhere ~10 m along the way from `pos` to the open ground round control point `point`
    /// (`None` if there's no way).
    pub fn towards(&self, point: usize, pos: Vec3) -> Option<Vec3> {
        let field = self.fields.get(point)?;
        let n = self.n;
        let index = |v: f32| (((v - self.origin) / VCELL).max(0.0) as usize).min(n - 1);
        let (mut ix, mut iz) = (index(pos.x), index(pos.z));
        // Parked up against something: start from the nearest cell that's on the way.
        if !field[ix * n + iz].is_finite() {
            let near = (-3isize..=3)
                .flat_map(|dx| (-3isize..=3).map(move |dz| (dx, dz)))
                .map(|(dx, dz)| (ix as isize + dx, iz as isize + dz))
                .filter(|(jx, jz)| *jx >= 0 && *jz >= 0 && (*jx as usize) < n && (*jz as usize) < n)
                .map(|(jx, jz)| (jx as usize, jz as usize))
                .filter(|(jx, jz)| field[jx * n + jz].is_finite())
                .min_by_key(|(jx, jz)| (*jx as isize - ix as isize).abs() + (*jz as isize - iz as isize).abs())?;
            (ix, iz) = near;
        }
        for _ in 0..5 {
            let mut best = (field[ix * n + iz], ix, iz);
            for dx in -1isize..=1 {
                for dz in -1isize..=1 {
                    let (jx, jz) = (ix as isize + dx, iz as isize + dz);
                    if jx < 0 || jz < 0 || jx >= n as isize || jz >= n as isize {
                        continue;
                    }
                    let d = field[jx as usize * n + jz as usize];
                    if d < best.0 {
                        best = (d, jx as usize, jz as usize);
                    }
                }
            }
            (ix, iz) = (best.1, best.2);
        }
        let (x, z) = (self.origin + (ix as f32 + 0.5) * VCELL, self.origin + (iz as f32 + 0.5) * VCELL);
        Some(Vec3::new(x, crate::terrain::height(x, z), z))
    }
}

/// The map checks, as functions so every map can be checked (each map's own test file picks it
/// first: `tests/maps_*.rs`; the game's own map runs them in `tests` below). They panic with what's
/// wrong.
pub mod checks {
    use super::*;
    use crate::map::StructureKind;

    fn structures(kind: StructureKind) -> Vec<&'static crate::map::StructureJson> {
        crate::map::map().structures.iter().filter(|s| s.kind == kind && !s.ruined).collect()
    }

    /// The place nearest (x, z) at about height `y` above the structure's ground.
    fn place(s: &crate::map::StructureJson, local: Vec3) -> u32 {
        let g = crate::terrain::height(s.x, s.z);
        let p = Vec3::new(s.x, g, s.z) + crate::level::turned(local, s.rot);
        let nav = nav();
        nav.nodes_near(p, 1.5)
            .into_iter()
            .min_by(|&a, &b| nav.nodes[a as usize].pos.distance(p).total_cmp(&nav.nodes[b as usize].pos.distance(p)))
            .unwrap_or_else(|| panic!("no place near {p} on the {} at ({}, {})", s.kind, s.x, s.z))
    }

    /// The two home bases.
    fn bases() -> [Vec3; 2] {
        let points = crate::conquest::points();
        [Team::Cobalt, Team::Ember].map(|t| points[crate::conquest::home_point(t)].pos)
    }

    /// Every objective, and the upper floors, roofs, catwalks and lookouts of the building set,
    /// can be reached on foot from both bases (the grid's links match what players can really
    /// do: `level::tests` walks some of these for real).
    pub fn everything_meant_to_be_reachable_is() {
        let nav = nav();
        for base in bases() {
            let from = nav.node_at(base).unwrap_or_else(|| panic!("nowhere to stand at the base {base}"));
            let seen = nav.reachable(from);
            let check = |what: String, i: u32| assert!(seen[i as usize], "can't get to {what} ({}) from {base}", nav.nodes[i as usize].pos);
            for p in crate::conquest::points() {
                check(format!("point {}", p.name), nav.node_at(p.pos).unwrap_or_else(|| panic!("nowhere to stand at point {}", p.name)));
            }
            for s in structures(StructureKind::Mast) {
                check("the mast's lookout".into(), place(s, Vec3::new(-2.0, 12.0, -2.0)));
            }
            for s in structures(StructureKind::Hangar) {
                check("a hangar catwalk".into(), place(s, Vec3::new(0.0, 4.0, 7.8)));
            }
            for s in structures(StructureKind::Depot) {
                check("a depot mezzanine".into(), place(s, Vec3::new(0.0, 3.2, 6.0)));
            }
            for s in structures(StructureKind::Hab) {
                check("a hab roof".into(), place(s, Vec3::new(0.0, 3.3, 0.0)));
            }
            for s in structures(StructureKind::Gatehouse) {
                check("a guard room roof".into(), place(s, Vec3::new(-7.5, 3.3, 0.0)));
            }
            for s in structures(StructureKind::House) {
                check("a house roof".into(), place(s, Vec3::new(0.0, 6.4, -1.5)));
            }
            // Every crate and health pack (bots go to them: one walled in by a ruin on Narrows had
            // them walking straight at it, into a corner of C's compound, for minutes).
            let mut missed = Vec::new();
            for s in crate::supply::supplies() {
                use crate::map::SupplyKind;
                let range = match s.kind {
                    SupplyKind::Pad => continue,
                    SupplyKind::Ammo => crate::supply::CRATE_RANGE,
                    SupplyKind::Medkit | SupplyKind::BigMedkit => crate::supply::MEDKIT_RANGE,
                };
                let reached = nav.nodes_near(s.pos, range + 1.0).iter().any(|&i| seen[i as usize] && crate::supply::in_reach(s.pos, nav.nodes[i as usize].pos, range));
                if !reached {
                    missed.push(format!("the {:?} at {}", s.kind, s.pos));
                }
            }
            assert!(missed.is_empty(), "can't get from {base} to {}", missed.join(", "));
        }
    }

    /// The building set's rule: anything you can go inside has at least two ways in (on different
    /// sides), so it's never a trap. (The pillbox is the exception, by design: a strongpoint you
    /// commit to, with one door at the back.)
    pub fn rooms_have_two_ways_in() {
        let nav = nav();
        for kind in [StructureKind::House, StructureKind::Hab, StructureKind::Depot, StructureKind::Hangar] {
            for s in structures(kind) {
                let (w, d) = s.extent();
                let g = crate::terrain::height(s.x, s.z);
                let inside = |p: Vec3| (p.x - s.x).abs() < w / 2.0 - 0.5 && (p.z - s.z).abs() < d / 2.0 - 0.5 && p.y < g + 1.0;
                // Ways out at ground level: links from inside to outside, grouped where they're
                // within 2.5 m of each other (one doorway).
                let mut exits: Vec<Vec3> = Vec::new();
                for (i, n) in nav.nodes.iter().enumerate() {
                    if !inside(n.pos) {
                        continue;
                    }
                    for e in nav.out(i as u32) {
                        let to = nav.nodes[e.to as usize].pos;
                        if !inside(to) && !exits.iter().any(|x| x.distance(to) < 2.5) {
                            exits.push(to);
                        }
                    }
                }
                assert!(exits.len() >= 2, "the {kind} at ({}, {}) has {} way(s) in", s.x, s.z, exits.len());
            }
        }
    }

    /// From each base, following each point's flow field gets there.
    pub fn flow_fields_lead_to_their_points() {
        let nav = nav();
        let fields = fields();
        let points = crate::conquest::points();
        for (i, p) in points.iter().enumerate() {
            for start in bases() {
                let mut at = nav.node_at(start).unwrap();
                for _ in 0..4000 {
                    if fields.direct[i].dist[at as usize] == 0.0 {
                        break;
                    }
                    at = nav.step(&fields.direct[i], at).unwrap_or_else(|| panic!("no way on to {} from {start}", p.name)).0;
                }
                assert!((nav.nodes[at as usize].pos - p.pos).xz().length() < 6.0, "didn't reach {} from {start}", p.name);
            }
        }
    }

    /// Every contested point has places to defend it from, which each team can walk to from its
    /// base (the best on Highlands' B and D were once on top of a pillbox, with no way up).
    pub fn every_contested_point_has_posts_for_both_teams() {
        let nav = nav();
        for (i, p) in crate::conquest::points().iter().enumerate() {
            if p.home.is_some() {
                continue;
            }
            for team in [Team::Cobalt, Team::Ember] {
                assert!(posts(i, team).len() >= 3, "{} for {team:?}: {:?}", p.name, posts(i, team));
                let seen = nav.reachable(nav.node_at(bases()[team.index()]).expect("a base on the grid"));
                for at in posts(i, team) {
                    assert!(seen[nav.node_at(*at).unwrap() as usize], "{team:?} can't get to its post at {at} on {}", p.name);
                }
            }
        }
    }

    /// A vehicle setting off from a base (a little way out, towards the middle of the map) finds
    /// its way to every point.
    pub fn vehicles_can_get_from_the_bases_to_every_point() {
        let v = vehicle_nav();
        for (i, p) in crate::conquest::points().iter().enumerate() {
            for base in bases() {
                let mut at = base - base.with_y(0.0).normalize_or_zero() * 14.0;
                for _ in 0..300 {
                    match v.towards(i, at) {
                        Some(next) => at = next,
                        None => panic!("no way for a vehicle to {} from {base}", p.name),
                    }
                }
                assert!((at - p.pos).xz().length() < p.radius + 28.0, "a vehicle doesn't get to {}: {at}", p.name);
            }
        }
    }

    /// Both teams have as far to walk to the middle point (the neutral one nearest both bases):
    /// within 5 m. Whoever gets there first digs in: on Atoll a 9 m (one second) head start had
    /// one team winning 56% of bot matches, and overcorrecting by 12 m gave the other 58%.
    /// (`cargo run -p shared --example routes -- <map>` prints every route.)
    pub fn the_middle_point_is_as_far_for_both_teams() {
        let nav = nav();
        let pts = crate::conquest::points();
        let walk = |i: usize| -> Vec<f32> {
            let field = nav.field(&nav.nodes_near(pts[i].pos, pts[i].radius * 0.6), None, |_| false);
            pts.iter().filter(|p| p.home.is_some()).map(|p| field.dist[nav.node_at(p.pos).expect("a base on the grid") as usize]).collect()
        };
        let (name, d) = (0..pts.len())
            .filter(|&i| pts[i].home.is_none())
            .map(|i| (pts[i].name, walk(i)))
            .min_by(|a, b| a.1.iter().copied().fold(0.0, f32::max).total_cmp(&b.1.iter().copied().fold(0.0, f32::max)))
            .expect("a neutral point");
        assert!((d[0] - d[1]).abs() < 5.0, "{name} is {:.0} m from one base and {:.0} m from the other", d[0], d[1]);
    }

    /// Every map check.
    pub fn all() {
        the_middle_point_is_as_far_for_both_teams();
        everything_meant_to_be_reachable_is();
        rooms_have_two_ways_in();
        flow_fields_lead_to_their_points();
        every_contested_point_has_posts_for_both_teams();
        vehicles_can_get_from_the_bases_to_every_point();
    }
}

#[cfg(test)]
mod tests {
    use super::checks;

    #[test]
    fn everything_meant_to_be_reachable_is() {
        checks::everything_meant_to_be_reachable_is();
    }

    #[test]
    fn the_middle_point_is_as_far_for_both_teams() {
        checks::the_middle_point_is_as_far_for_both_teams();
    }

    #[test]
    fn rooms_have_two_ways_in() {
        checks::rooms_have_two_ways_in();
    }

    #[test]
    fn flow_fields_lead_to_their_points() {
        checks::flow_fields_lead_to_their_points();
    }

    #[test]
    fn every_contested_point_has_posts_for_both_teams() {
        checks::every_contested_point_has_posts_for_both_teams();
    }

    #[test]
    fn vehicles_can_get_from_the_bases_to_every_point() {
        checks::vehicles_can_get_from_the_bases_to_every_point();
    }
}

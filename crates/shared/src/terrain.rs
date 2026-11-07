//! The ground: a heightfield generated from the map's terrain settings. Everything that needs to
//! know where the ground is (character movement, shots, spawns, vehicles, rendering) asks this
//! module, so they all agree.
//!
//! The heights are computed once on a regular grid (seeded value noise, flattened under
//! objectives and structures, rising at the map's edge), and [`height`] interpolates that grid.
//! The physics collider and the rendered mesh are built from the same grid. Only arithmetic is
//! used (no trig), so native and browser builds produce identical heights, which keeps client
//! prediction exact.

use crate::map::map;
use bevy::prelude::*;
use std::sync::OnceLock;

pub struct Grid {
    /// Samples along each axis.
    pub n: usize,
    pub cell: f32,
    /// World X/Z of sample (0, 0).
    pub origin: f32,
    /// `heights[ix * n + iz]`.
    pub heights: Vec<f32>,
}

impl Grid {
    pub fn at(&self, ix: usize, iz: usize) -> f32 {
        self.heights[ix.min(self.n - 1) * self.n + iz.min(self.n - 1)]
    }
}

pub fn grid() -> &'static Grid {
    static GRID: OnceLock<Grid> = OnceLock::new();
    GRID.get_or_init(build_grid)
}

/// Ground height at a point.
pub fn height(x: f32, z: f32) -> f32 {
    let g = grid();
    let fx = ((x - g.origin) / g.cell).clamp(0.0, (g.n - 1) as f32);
    let fz = ((z - g.origin) / g.cell).clamp(0.0, (g.n - 1) as f32);
    let (ix, iz) = (fx.floor() as usize, fz.floor() as usize);
    let (tx, tz) = (fx - ix as f32, fz - iz as f32);
    let h00 = g.at(ix, iz);
    let h10 = g.at(ix + 1, iz);
    let h01 = g.at(ix, iz + 1);
    let h11 = g.at(ix + 1, iz + 1);
    let a = h00 + (h10 - h00) * tx;
    let b = h01 + (h11 - h01) * tx;
    a + (b - a) * tz
}

pub fn height_at(p: Vec3) -> f32 {
    height(p.x, p.z)
}

/// Where the segment `a -> b` first goes below the ground, as a fraction along it. Marches in
/// steps of at most a metre, then refines by bisection.
pub fn segment_hit(a: Vec3, b: Vec3) -> Option<f32> {
    let below = |p: Vec3| p.y < height_at(p);
    if below(a) {
        return Some(0.0);
    }
    let steps = ((b - a).length().ceil() as usize).clamp(1, 512);
    let mut prev = 0.0;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        if below(a.lerp(b, t)) {
            let (mut lo, mut hi) = (prev, t);
            for _ in 0..20 {
                let mid = (lo + hi) * 0.5;
                if below(a.lerp(b, mid)) { hi = mid } else { lo = mid }
            }
            return Some(hi);
        }
        prev = t;
    }
    None
}

/// The ground's physics collider and where to put it.
pub fn collider() -> (avian3d::prelude::Collider, Vec3) {
    let g = grid();
    let rows: Vec<Vec<f32>> = (0..g.n).map(|ix| (0..g.n).map(|iz| g.at(ix, iz)).collect()).collect();
    let size = g.cell * (g.n - 1) as f32;
    // Avian centres the heightfield on its position, with rows along X and columns along Z.
    let center = g.origin + size / 2.0;
    (avian3d::prelude::Collider::heightfield(rows, Vec3::new(size, 1.0, size)), Vec3::new(center, 0.0, center))
}

// ---------------------------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------------------------

fn hash(x: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (z as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h % 65_536) as f32 / 65_535.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Value noise in [-1, 1].
fn value_noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor() as i32, z.floor() as i32);
    let (tx, tz) = (smooth(x - ix as f32), smooth(z - iz as f32));
    let a = hash(ix, iz, seed);
    let b = hash(ix + 1, iz, seed);
    let c = hash(ix, iz + 1, seed);
    let d = hash(ix + 1, iz + 1, seed);
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    (top + (bottom - top) * tz) * 2.0 - 1.0
}

/// The raw hills, before flattening.
fn hills(x: f32, z: f32) -> f32 {
    let t = &map().terrain;
    let mut sum = 0.0;
    let mut amp = t.amplitude;
    let mut freq = 1.0 / t.scale;
    for octave in 0..t.octaves {
        sum += value_noise(x * freq, z * freq, t.seed.wrapping_add(octave)) * amp;
        amp *= 0.45;
        freq *= 2.1;
    }
    sum
}

fn build_grid() -> Grid {
    let m = map();
    let cell = m.terrain.cell;
    let n = (2.0 * m.half_size / cell).round() as usize + 1;
    let origin = -m.half_size;

    // Areas to flatten: (x, z, radius). Each is levelled to the hill height at its centre, except
    // that anything within 40m of a control point (its vehicle pads, a bunker) takes the point's
    // height, so a base and its surroundings form one level area. Points go last so they win.
    let level_of = |x: f32, z: f32| {
        m.points
            .iter()
            .find(|p| (p.x - x).hypot(p.z - z) < 40.0)
            .map_or_else(|| hills(x, z), |p| hills(p.x, p.z))
    };
    let mut flats: Vec<(f32, f32, f32)> = Vec::new();
    flats.extend(m.vehicles.iter().map(|v| (v.x, v.z, 7.0)));
    flats.extend(m.structures.iter().map(|s| (s.x, s.z, s.footprint())));
    flats.push((m.test_range.x, m.test_range.z, m.test_range.radius));
    flats.extend(m.points.iter().map(|p| (p.x, p.z, p.radius + 6.0)));
    let targets: Vec<f32> = flats.iter().map(|(x, z, _)| level_of(*x, *z)).collect();
    const BLEND: f32 = 10.0;

    let mut heights = Vec::with_capacity(n * n);
    for ix in 0..n {
        for iz in 0..n {
            let x = origin + ix as f32 * cell;
            let z = origin + iz as f32 * cell;
            let mut h = hills(x, z);
            for ((fx, fz, r), target) in flats.iter().zip(&targets) {
                let d = ((x - fx) * (x - fx) + (z - fz) * (z - fz)).sqrt();
                if d < r + BLEND {
                    let k = 1.0 - smooth(((d - r) / BLEND).clamp(0.0, 1.0));
                    h += (target - h) * k;
                }
            }
            // Rise towards the edge, so the map is a valley you can't see out of.
            let edge = m.half_size - x.abs().max(z.abs());
            if edge < m.terrain.edge_width {
                let t = 1.0 - edge / m.terrain.edge_width;
                h += m.terrain.edge_rise * t * t;
            }
            heights.push(h);
        }
    }
    Grid { n, cell, origin, heights }
}

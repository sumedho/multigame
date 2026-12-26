//! The ground: a heightfield generated from the map's terrain settings and features. Everything
//! that needs to know where the ground is (character movement, shots, spawns, vehicles,
//! rendering) asks this module, so they all agree.
//!
//! The heights are computed once on a regular grid: seeded value noise, shaped by the map's
//! designed [`Feature`]s (ridges, trenches, plateaus, roads), flattened under objectives and
//! structures, and rising at the map's edge. [`height`] interpolates that grid. The physics
//! collider and the rendered mesh are built from the same grid. Only arithmetic (and `sqrt`, which
//! is exactly rounded everywhere) is used, no trig, so native and browser builds produce
//! identical heights, which keeps client prediction exact.
//!
//! The free functions use the game's map; [`Grid::build`] makes a grid for any map (the editor).

use crate::map::{Feature, MapDef, map};
use bevy::prelude::*;
use std::sync::OnceLock;

#[derive(Clone)]
pub struct Grid {
    /// Samples along each axis.
    pub n: usize,
    pub cell: f32,
    /// World X/Z of sample (0, 0).
    pub origin: f32,
    /// `heights[ix * n + iz]`.
    pub heights: Vec<f32>,
    /// Water surface height at each sample (`f32::NEG_INFINITY` where there's none). There's
    /// water wherever this is above the ground.
    pub water: Vec<f32>,
}

/// Deeper than this and you're swimming, not wading.
pub const SWIM_DEPTH: f32 = 1.0;

impl Grid {
    pub fn at(&self, ix: usize, iz: usize) -> f32 {
        self.heights[ix.min(self.n - 1) * self.n + iz.min(self.n - 1)]
    }

    /// Ground height at a point.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let fx = ((x - self.origin) / self.cell).clamp(0.0, (self.n - 1) as f32);
        let fz = ((z - self.origin) / self.cell).clamp(0.0, (self.n - 1) as f32);
        let (ix, iz) = (fx.floor() as usize, fz.floor() as usize);
        let (tx, tz) = (fx - ix as f32, fz - iz as f32);
        let h00 = self.at(ix, iz);
        let h10 = self.at(ix + 1, iz);
        let h01 = self.at(ix, iz + 1);
        let h11 = self.at(ix + 1, iz + 1);
        let a = h00 + (h10 - h00) * tx;
        let b = h01 + (h11 - h01) * tx;
        a + (b - a) * tz
    }

    /// The water surface at a point, if there's water there.
    pub fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        let ix = (((x - self.origin) / self.cell).round().max(0.0) as usize).min(self.n - 1);
        let iz = (((z - self.origin) / self.cell).round().max(0.0) as usize).min(self.n - 1);
        let level = self.water[ix * self.n + iz];
        (level > self.height(x, z)).then_some(level)
    }

    /// How deep the water is at a point (0 on dry land).
    pub fn water_depth(&self, x: f32, z: f32) -> f32 {
        self.water_level(x, z).map_or(0.0, |w| w - self.height(x, z))
    }

    /// The ground, or the water's surface where that's higher: what shots and sight stop at.
    pub fn surface(&self, x: f32, z: f32) -> f32 {
        let ground = self.height(x, z);
        self.water_level(x, z).map_or(ground, |w| w.max(ground))
    }

    /// Like [`Grid::segment_hit`], but stopping at the water's surface too.
    pub fn segment_hit_surface(&self, a: Vec3, b: Vec3) -> Option<f32> {
        self.segment_hit_with(a, b, |p| p.y < self.surface(p.x, p.z))
    }

    /// Where the segment `a -> b` first goes below the ground, as a fraction along it. Marches in
    /// steps of at most a metre, then refines by bisection.
    pub fn segment_hit(&self, a: Vec3, b: Vec3) -> Option<f32> {
        self.segment_hit_with(a, b, |p| p.y < self.height(p.x, p.z))
    }

    fn segment_hit_with(&self, a: Vec3, b: Vec3, below: impl Fn(Vec3) -> bool) -> Option<f32> {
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

    /// Build the heightfield for a map.
    pub fn build(m: &MapDef) -> Grid {
        build_grid(m)
    }
}

pub fn grid() -> &'static Grid {
    static GRID: OnceLock<Grid> = OnceLock::new();
    GRID.get_or_init(|| build_grid(map()))
}

/// Ground height at a point.
pub fn height(x: f32, z: f32) -> f32 {
    grid().height(x, z)
}

pub fn height_at(p: Vec3) -> f32 {
    height(p.x, p.z)
}

/// Where the segment `a -> b` first goes below the ground, as a fraction along it.
pub fn segment_hit(a: Vec3, b: Vec3) -> Option<f32> {
    grid().segment_hit(a, b)
}

/// The water surface at a point on the game's map, if there's water there.
pub fn water_level(x: f32, z: f32) -> Option<f32> {
    grid().water_level(x, z)
}

/// Whether someone standing (or floating) with their feet at `feet` is out of their depth.
pub fn is_swimming(feet: Vec3) -> bool {
    water_level(feet.x, feet.z).is_some_and(|w| w - feet.y > SWIM_DEPTH && grid().water_depth(feet.x, feet.z) > SWIM_DEPTH)
}

/// One vertex of the water's surface: where it is (at rest), how deep the water under it is
/// (negative on the bank, where the surface runs into the ground), and how much it bobs with the
/// waves (none at the shore).
#[derive(Clone, Copy, Debug)]
pub struct WaterVertex {
    pub pos: Vec3,
    pub depth: f32,
    pub wave: f32,
}

/// How high the waves get over deep water (metres).
pub const WAVE_HEIGHT: f32 = 0.14;

/// The surface of the rivers, lakes and sea as triangles (three vertices each, so each facet can
/// be flat-shaded): one continuous sheet, with no steps between cells. Each grid point gets a
/// water height (its own; on the bank, the highest of its wet neighbours'), and the sheet carries
/// on into the banks so it meets the ground in a clean shoreline. For drawing only: swimming and
/// shots use [`Grid::water_level`].
pub fn water_surface(g: &Grid) -> Vec<WaterVertex> {
    let n = g.n;
    let idx = |ix: usize, iz: usize| ix * n + iz;
    let wet = |i: usize| g.water[i] > g.heights[i];
    let mut level = vec![None; n * n];
    for ix in 0..n {
        for iz in 0..n {
            let i = idx(ix, iz);
            level[i] = if wet(i) {
                Some(g.water[i])
            } else {
                let mut best: Option<f32> = None;
                for (dx, dz) in (-1i32..=1).flat_map(|dx| (-1i32..=1).map(move |dz| (dx, dz))) {
                    let (x, z) = (ix as i32 + dx, iz as i32 + dz);
                    if x >= 0 && z >= 0 && x < n as i32 && z < n as i32 {
                        let j = idx(x as usize, z as usize);
                        if wet(j) {
                            best = Some(best.map_or(g.water[j], |b| b.max(g.water[j])));
                        }
                    }
                }
                best
            };
        }
    }
    let vertex = |ix: usize, iz: usize| {
        let i = idx(ix, iz);
        let l = level[i].unwrap_or(g.heights[i]);
        let depth = l - g.heights[i];
        WaterVertex {
            pos: Vec3::new(g.origin + ix as f32 * g.cell, l, g.origin + iz as f32 * g.cell),
            depth,
            wave: WAVE_HEIGHT * (depth / 1.2).clamp(0.0, 1.0),
        }
    };
    let mut out = Vec::new();
    for ix in 0..n - 1 {
        for iz in 0..n - 1 {
            let corners = [(ix, iz), (ix + 1, iz), (ix, iz + 1), (ix + 1, iz + 1)];
            if !corners.iter().any(|&(x, z)| wet(idx(x, z))) || corners.iter().any(|&(x, z)| level[idx(x, z)].is_none()) {
                continue;
            }
            let [a, b, c, d] = corners.map(|(x, z)| vertex(x, z));
            out.extend([a, c, b, b, c, d]);
        }
    }
    out
}

/// A simple colour for water `depth` deep (sRGB, with alpha): foam at the edge, turquoise
/// shallows, deep blue. (The game's shader does this per pixel; the editor uses this.)
pub fn water_tint(depth: f32) -> [f32; 4] {
    if depth < 0.05 {
        return [0.8, 0.93, 0.95, 0.8];
    }
    let t = (depth / 2.0).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    let (s, d) = (Vec3::new(0.22, 0.58, 0.62), Vec3::new(0.05, 0.2, 0.36));
    let c = s.lerp(d, t);
    [c.x, c.y, c.z, 0.75 + 0.2 * t]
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

/// The hills, before features and flattening; symmetric if the map asks (the average of the noise
/// and its mirror image, so it's continuous across the middle).
fn hills(m: &MapDef, x: f32, z: f32) -> f32 {
    use crate::map::Symmetry;
    match m.terrain.symmetry {
        Symmetry::None => noise_hills(m, x, z),
        Symmetry::Point => (noise_hills(m, x, z) + noise_hills(m, -x, -z)) * 0.5,
        Symmetry::MirrorX => (noise_hills(m, x, z) + noise_hills(m, -x, z)) * 0.5,
    }
}

fn noise_hills(m: &MapDef, x: f32, z: f32) -> f32 {
    let t = &m.terrain;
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

/// Distance from (x, z) to a path, and the nearest point on it.
pub fn path_distance(path: &[[f32; 2]], x: f32, z: f32) -> (f32, [f32; 2]) {
    let mut best = (f32::MAX, [x, z]);
    if path.len() == 1 {
        let [px, pz] = path[0];
        return (((x - px) * (x - px) + (z - pz) * (z - pz)).sqrt(), path[0]);
    }
    for seg in path.windows(2) {
        let ([ax, az], [bx, bz]) = (seg[0], seg[1]);
        let (dx, dz) = (bx - ax, bz - az);
        let len2 = dx * dx + dz * dz;
        let t = if len2 > 0.0 { (((x - ax) * dx + (z - az) * dz) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let (cx, cz) = (ax + dx * t, az + dz * t);
        let d = ((x - cx) * (x - cx) + (z - cz) * (z - cz)).sqrt();
        if d < best.0 {
            best = (d, [cx, cz]);
        }
    }
    best
}

/// The noise plus the designed landforms (everything except flattening and the edge).
/// The hills on the map's base, with its lands raised out of it: the ground before the other
/// features (plateaus, rivers and lakes are levelled relative to this).
fn landform(m: &MapDef, x: f32, z: f32) -> f32 {
    // The highest of the lands here (overlapping ones don't stack).
    let mut land = 0.0f32;
    for f in &m.features {
        if let Feature::Land { points, width, height, shore } = f {
            let (d, _) = path_distance(points, x, z);
            let t = ((d - width * 0.5) / shore.max(1.0)).clamp(0.0, 1.0);
            land = land.max(height * (1.0 - smooth(t)));
        }
    }
    hills(m, x, z) + m.terrain.base + land
}

fn shaped(m: &MapDef, x: f32, z: f32) -> f32 {
    shaped_with(m, x, z, true)
}

/// Whether a plateau is a hill (a long, drivable ramp) rather than a mesa with a steep edge.
fn is_hill(f: &Feature) -> bool {
    matches!(f, Feature::Plateau { ramp, .. } if *ramp != crate::map::DEFAULT_RAMP)
}

/// The shaped ground, with or without the hills (`is_hill`).
fn shaped_with(m: &MapDef, x: f32, z: f32, hills: bool) -> f32 {
    let mut h = landform(m, x, z);
    // `dry_hills`: how much of a ridge or hill this spot gets. All of it on dry land (and on a
    // reef), none under the sea: the shore stays where the lands put it.
    let dry = match m.terrain.sea_level {
        Some(sea) if m.terrain.dry_hills => smooth(((h - sea + 0.2) / 0.6).clamp(0.0, 1.0)),
        _ => 1.0,
    };
    for f in &m.features {
        if !hills && is_hill(f) {
            continue;
        }
        match f {
            Feature::Ridge { points, width, height } => {
                let (d, _) = path_distance(points, x, z);
                h += dry * height * (1.0 - smooth((d / (width * 0.5)).clamp(0.0, 1.0)));
            }
            Feature::Trench { points, width, depth } => {
                let (d, _) = path_distance(points, x, z);
                // Steep-sided: flat bottom over the middle half, then up to ground level.
                let t = ((d / (width * 0.5) - 0.5) * 2.0).clamp(0.0, 1.0);
                h -= depth * (1.0 - smooth(t));
            }
            Feature::Plateau { x: px, z: pz, radius, height, ramp } => {
                let d = ((x - px) * (x - px) + (z - pz) * (z - pz)).sqrt();
                let target = landform(m, *px, *pz) + height;
                let k = 1.0 - smooth(((d - radius) / ramp.max(1.0)).clamp(0.0, 1.0));
                h += (target - h) * k * if is_hill(f) { dry } else { 1.0 };
            }
            Feature::River { points, width, depth, fords } => {
                let (d, [cx, cz]) = path_distance(points, x, z);
                let half = width * 0.5;
                if d < half + 3.0 {
                    let surface = river_surface(m, cx, cz);
                    // Shallow enough to wade at a ford.
                    let ford = fords.iter().any(|f| ((f[0] - cx) * (f[0] - cx) + (f[1] - cz) * (f[1] - cz)).sqrt() < 6.0);
                    let bed = surface - if ford { SWIM_DEPTH * 0.6 } else { *depth };
                    // Flat bed over the middle, sloping up to the banks.
                    let t = ((d - half * 0.55) / (half * 0.45 + 3.0)).clamp(0.0, 1.0);
                    h = h.min(bed + (h - bed) * smooth(t));
                }
            }
            Feature::Lake { x: lx, z: lz, radius, depth } => {
                let d = ((x - lx) * (x - lx) + (z - lz) * (z - lz)).sqrt();
                if d < radius + 6.0 {
                    let bed = lake_surface(m, *lx, *lz) - depth;
                    let t = (d / (radius + 6.0)).clamp(0.0, 1.0);
                    h = h.min(bed + (h - bed) * smooth(t * t));
                }
            }
            Feature::Road { .. } | Feature::Land { .. } => {}
        }
    }
    h
}

/// A river's surface next to the point (cx, cz) on its centre line: a little below the land there.
fn river_surface(m: &MapDef, cx: f32, cz: f32) -> f32 {
    landform(m, cx, cz) - 0.6
}

fn lake_surface(m: &MapDef, x: f32, z: f32) -> f32 {
    landform(m, x, z) - 0.6
}

/// The water surface at a point: the sea, or a river or lake that reaches here
/// (`f32::NEG_INFINITY` for none).
fn water_at(m: &MapDef, x: f32, z: f32) -> f32 {
    let mut level = m.terrain.sea_level.unwrap_or(f32::NEG_INFINITY);
    for f in &m.features {
        match f {
            Feature::River { points, width, .. } => {
                let (d, [cx, cz]) = path_distance(points, x, z);
                if d < width * 0.5 + 3.0 {
                    level = level.max(river_surface(m, cx, cz));
                }
            }
            Feature::Lake { x: lx, z: lz, radius, .. } if ((x - lx) * (x - lx) + (z - lz) * (z - lz)).sqrt() < radius + 6.0 => {
                level = level.max(lake_surface(m, *lx, *lz));
            }
            _ => {}
        }
    }
    level
}

fn build_grid(m: &MapDef) -> Grid {
    let cell = m.terrain.cell;
    let n = (2.0 * m.half_size / cell).round() as usize + 1;
    let origin = -m.half_size;

    // Areas to flatten: (x, z, radius). Each is levelled to the shaped height at its centre,
    // except that anything within 45m of a control point (its vehicle pads, a bunker) takes the
    // point's height, so a base and its surroundings form one level area. Later ones win:
    // structures, then the test range, vehicle pads (which must be level), and points last.
    // Hills (plateaus with a long ramp) don't count in that: something on a hill's slope near a
    // point sits that much lower than the point, not on a step cut to the point's height.
    let level_of = |x: f32, z: f32| {
        m.points.iter().find(|p| (p.x - x).hypot(p.z - z) < 45.0).map_or_else(
            || shaped(m, x, z),
            // (Exactly the point's height where there are no hills: the two `shaped`s are the same sum.)
            |p| shaped_with(m, p.x, p.z, false) + shaped(m, x, z) - shaped_with(m, x, z, false),
        )
    };
    let mut flats: Vec<(f32, f32, f32)> = Vec::new();
    // (Not under rocks and trees, which sit on the ground as it is, or bridges, which span rivers.)
    flats.extend(m.structures.iter().filter(|s| !matches!(s.kind, crate::map::StructureKind::Rocks | crate::map::StructureKind::Bridge | crate::map::StructureKind::Tree)).map(|s| (s.x, s.z, s.footprint())));
    flats.push((m.test_range.x, m.test_range.z, m.test_range.radius));
    flats.extend(m.vehicles.iter().map(|v| (v.x, v.z, 7.0)));
    flats.extend(m.points.iter().map(|p| (p.x, p.z, p.radius + 6.0)));
    let targets: Vec<f32> = flats.iter().map(|(x, z, _)| level_of(*x, *z)).collect();
    const BLEND: f32 = 10.0;
    let roads: Vec<(&Vec<[f32; 2]>, f32)> = m
        .features
        .iter()
        .filter_map(|f| match f {
            Feature::Road { points, width } => Some((points, *width)),
            _ => None,
        })
        .collect();

    let mut heights = Vec::with_capacity(n * n);
    let mut water = Vec::with_capacity(n * n);
    for ix in 0..n {
        for iz in 0..n {
            let x = origin + ix as f32 * cell;
            let z = origin + iz as f32 * cell;
            let mut h = shaped(m, x, z);
            // Roads: level across, taking the height of the road's centre line.
            for (points, width) in &roads {
                let (d, [cx, cz]) = path_distance(points, x, z);
                if d < width * 0.5 + 4.0 {
                    let k = 1.0 - smooth(((d - width * 0.5) / 4.0).clamp(0.0, 1.0));
                    h += (shaped(m, cx, cz) - h) * k;
                }
            }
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
            water.push(water_at(m, x, z));
        }
    }
    Grid { n, cell, origin, heights, water }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_map(features: Vec<Feature>) -> MapDef {
        let mut m = crate::map::parse(crate::map::DEFAULT_MAP_JSON).unwrap();
        m.features = features;
        m
    }

    #[test]
    fn features_shape_the_ground() {
        let plain = Grid::build(&test_map(vec![]));
        // (Somewhere clear of structures, which flatten the ground round them.)
        let path = vec![[0.0, 140.0], [60.0, 140.0]];
        let ridge = Grid::build(&test_map(vec![Feature::Ridge { points: path.clone(), width: 20.0, height: 6.0 }]));
        let trench = Grid::build(&test_map(vec![Feature::Trench { points: path, width: 8.0, depth: 3.0 }]));
        let (x, z) = (30.0, 140.0);
        assert!((ridge.height(x, z) - plain.height(x, z) - 6.0).abs() < 0.5, "ridge crest");
        assert!((plain.height(x, z) - trench.height(x, z) - 3.0).abs() < 0.5, "trench floor");
        // Away from them, unchanged.
        assert!((ridge.height(x + 80.0, z) - plain.height(x + 80.0, z)).abs() < 1e-4);
    }

    #[test]
    fn a_hill_raises_a_point_and_what_stands_on_its_slopes_follows_it() {
        // Point A at (-160, 0); the wall at (-150, 40) is 41 m from it.
        let (a, wall) = ((-160.0, 0.0), (-150.0, 40.0));
        let flat = Grid::build(&test_map(vec![]));
        // Near a point, things stand at the point's height...
        assert!((flat.height(wall.0, wall.1) - flat.height(a.0, a.1)).abs() < 0.01);
        // ...but on a hill they're on its slope, not on a step cut to the top.
        let hill = Feature::Plateau { x: a.0, z: a.1, radius: 12.0, height: 6.0, ramp: 40.0 };
        let raised = Grid::build(&test_map(vec![hill]));
        let top = raised.height(a.0, a.1);
        assert!((top - flat.height(a.0, a.1) - 6.0).abs() < 0.5, "the point is up on the hill: {top}");
        let below = top - raised.height(wall.0, wall.1);
        assert!(below > 2.0 && below < 6.0, "the wall should be part way down the slope: {below} m below the top");
        // And the slope is gentle enough to drive up, all the way out.
        let mut worst = 0.0f32;
        for i in 0..40 {
            let x = a.0 + 10.0 + i as f32 * 1.0;
            worst = worst.max((raised.height(x + 1.0, a.1) - raised.height(x, a.1)).abs());
        }
        assert!(worst < 0.35, "steepest {worst}");
    }

    #[test]
    fn the_game_grid_matches_a_fresh_build() {
        let fresh = Grid::build(map());
        assert_eq!(fresh.heights, grid().heights);
    }

    #[test]
    fn rivers_are_deep_except_at_fords() {
        let g = grid();
        // The west river, between its centre-lane bridge and the south road's.
        assert!(g.water_depth(-118.5, -25.0) > SWIM_DEPTH, "mid-river should be deep");
        // A ford on the north lane.
        let ford = g.water_depth(-117.5, 95.0);
        assert!(ford > 0.0 && ford < SWIM_DEPTH, "the ford should be wadeable: {ford}");
        // Dry land well away from it.
        assert!(g.water_level(-90.0, -25.0).is_none());
    }

    #[test]
    fn the_water_surface_is_one_sheet_reaching_the_banks() {
        let surface = water_surface(grid());
        assert!(!surface.is_empty() && surface.len().is_multiple_of(3));
        // Vertices at the same spot agree on the height: no steps between cells.
        let mut at = std::collections::HashMap::new();
        for v in &surface {
            let key = ((v.pos.x * 10.0).round() as i32, (v.pos.z * 10.0).round() as i32);
            let h = *at.entry(key).or_insert(v.pos.y);
            assert!((h - v.pos.y).abs() < 1e-4, "a step in the water at {}", v.pos);
        }
        // It runs into the banks (where it doesn't move) and bobs out in the middle.
        assert!(surface.iter().any(|v| v.depth < 0.0 && v.wave == 0.0));
        assert!(surface.iter().any(|v| v.wave > 0.1));
    }

    #[test]
    fn the_sea_floods_low_ground() {
        let mut m = test_map(vec![]);
        m.terrain.sea_level = Some(-3.0);
        let g = Grid::build(&m);
        let low = (0..g.n * g.n).find(|&i| g.heights[i] < -4.0).expect("some low ground");
        let (x, z) = (g.origin + (low / g.n) as f32 * g.cell, g.origin + (low % g.n) as f32 * g.cell);
        assert_eq!(g.water_level(x, z), Some(-3.0));
        assert_eq!(g.surface(x, z), -3.0);
    }
}

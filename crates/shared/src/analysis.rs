//! Map analysis for level design: how exposed each spot is (how much of the ground around it can
//! see it). Used by the map editor's overlay; pure functions of a map, its terrain and its blocks.

use crate::level::Block;
use crate::terrain::Grid;
use bevy::prelude::*;

/// A value per cell over the map, in [0, 1].
#[derive(Clone, Debug)]
pub struct CellMap {
    pub origin: f32,
    pub cell: f32,
    /// Cells along each axis.
    pub n: usize,
    /// `values[ix * n + iz]`.
    pub values: Vec<f32>,
}

impl CellMap {
    pub fn at(&self, x: f32, z: f32) -> f32 {
        let ix = (((x - self.origin) / self.cell) as isize).clamp(0, self.n as isize - 1) as usize;
        let iz = (((z - self.origin) / self.cell) as isize).clamp(0, self.n as isize - 1) as usize;
        self.values[ix * self.n + iz]
    }

    pub fn centre(&self, ix: usize, iz: usize) -> (f32, f32) {
        (self.origin + (ix as f32 + 0.5) * self.cell, self.origin + (iz as f32 + 0.5) * self.cell)
    }
}

/// Whether someone standing at `a` (feet) can see someone standing at `b`: eye height to body
/// height, past the terrain and the given blocks.
pub fn can_see(grid: &Grid, blocks: &[&Block], a: Vec3, b: Vec3) -> bool {
    let eye = a + Vec3::Y * crate::movement::EYE_HEIGHT;
    let body = b + Vec3::Y * 1.1;
    grid.segment_hit_surface(eye, body).is_none() && !blocks.iter().any(|bl| bl.aabb().segment_hit(eye, body).is_some())
}

/// Exposure: for each `cell`-sized square, the fraction of ground within `range` metres from which
/// someone could see a person standing there. High values are open killing grounds; low values
/// are cover. `rows` limits the work to some rows of cells (all of them with `0..n`), so a caller
/// can spread it over frames; [`exposure_size`] gives `n`.
pub fn exposure_rows(grid: &Grid, blocks: &[Block], half_size: f32, cell: f32, range: f32, rows: std::ops::Range<usize>) -> Vec<f32> {
    let n = exposure_size(half_size, cell);
    let origin = -half_size;
    let centre = |i: usize| origin + (i as f32 + 0.5) * cell;
    let ground = |x: f32, z: f32| Vec3::new(x, grid.height(x, z), z);
    let reach = (range / cell).ceil() as isize;
    let mut out = Vec::with_capacity(rows.len() * n);
    for ix in rows {
        for iz in 0..n {
            let here = ground(centre(ix), centre(iz));
            // Only the blocks that could be in the way.
            let nearby: Vec<&Block> =
                blocks.iter().filter(|b| (b.center - here).with_y(0.0).length() < range + b.half_size.max_element()).collect();
            let (mut seen, mut total) = (0u32, 0u32);
            for dx in -reach..=reach {
                for dz in -reach..=reach {
                    let (jx, jz) = (ix as isize + dx, iz as isize + dz);
                    if (dx == 0 && dz == 0) || jx < 0 || jz < 0 || jx >= n as isize || jz >= n as isize {
                        continue;
                    }
                    let there = ground(centre(jx as usize), centre(jz as usize));
                    if (there - here).with_y(0.0).length() > range {
                        continue;
                    }
                    total += 1;
                    if can_see(grid, &nearby, there, here) {
                        seen += 1;
                    }
                }
            }
            out.push(if total == 0 { 0.0 } else { seen as f32 / total as f32 });
        }
    }
    out
}

pub fn exposure_size(half_size: f32, cell: f32) -> usize {
    (2.0 * half_size / cell).ceil() as usize
}

/// The whole exposure map at once.
pub fn exposure(grid: &Grid, blocks: &[Block], half_size: f32, cell: f32, range: f32) -> CellMap {
    let n = exposure_size(half_size, cell);
    CellMap { origin: -half_size, cell, n, values: exposure_rows(grid, blocks, half_size, cell, range, 0..n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Feature, parse, DEFAULT_MAP_JSON};

    #[test]
    fn a_ridge_hides_what_is_behind_it() {
        let mut m = parse(DEFAULT_MAP_JSON).unwrap();
        // Somewhere with nothing else on the map.
        m.features = vec![Feature::Ridge { points: vec![[-120.0, 150.0], [-80.0, 150.0]], width: 12.0, height: 6.0 }];
        let grid = Grid::build(&m);
        let a = Vec3::new(-100.0, grid.height(-100.0, 135.0), 135.0);
        let b = Vec3::new(-100.0, grid.height(-100.0, 165.0), 165.0);
        assert!(!can_see(&grid, &[], a, b), "the ridge should block the view");
        let c = Vec3::new(-100.0, grid.height(-100.0, 142.0), 142.0);
        assert!(can_see(&grid, &[], a, c), "same side of the ridge");
    }

    #[test]
    fn exposure_is_a_fraction() {
        let m = parse(DEFAULT_MAP_JSON).unwrap();
        let grid = Grid::build(&m);
        let blocks = crate::level::build_blocks(&m, &grid);
        let rows = exposure_rows(&grid, &blocks, m.half_size, 16.0, 40.0, 12..13);
        assert_eq!(rows.len(), exposure_size(m.half_size, 16.0));
        assert!(rows.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}

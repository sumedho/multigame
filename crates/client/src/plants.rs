//! Trees and undergrowth (cosmetic meshes; a tree's trunk is a real block from the map, see
//! `StructureKind::Tree`). They're merged into the level's chunks (`chunks.rs`), coloured per
//! facet like the boulders.
//!
//! What can't be shot or bumped into mustn't hide anyone: crowns start well over people's heads
//! (`CROWN_CLEAR`) and undergrowth stays below the knee (`PLANT_HEIGHT`). A test checks both.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use shared::level::{Block, PALETTE_ROCK, PALETTE_TRUNK};

use core::f32::consts::TAU;

use crate::clouds::lump;
use crate::look::Flora;
use crate::sky::hash;

/// The lowest any leaf hangs over the ground at the trunk, and the tallest undergrowth gets (m).
#[cfg(test)]
const CROWN_CLEAR: f32 = 4.5;
const PLANT_HEIGHT: f32 = 0.55;

/// Triangles with flat normals and a colour each, facing away from `inside`.
#[derive(Default)]
struct Builder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
}

impl Builder {
    fn tri(&mut self, mut t: [Vec3; 3], inside: Vec3, paint: impl Fn(Vec3) -> Vec3) {
        let mut n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        if n.dot((t[0] + t[1] + t[2]) / 3.0 - inside) < 0.0 {
            n = -n;
            t.swap(1, 2);
        }
        let c = paint(n);
        let c = Color::srgb(c.x, c.y, c.z).to_linear().to_f32_array();
        for p in t {
            self.positions.push(p.to_array());
            self.normals.push(n.to_array());
            self.colors.push(c);
        }
    }

    fn mesh(self) -> Mesh {
        let n = self.positions.len() as u32;
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_indices(Indices::U32((0..n).collect()))
    }
}

/// A piece of trunk filling (and never leaving) a box of `half` size: six-sided, a little gnarled
/// (a palm's is ringed).
pub fn trunk_mesh(flora: Flora, half: Vec3, seed: u32) -> Mesh {
    let mut out = Builder::default();
    let ring = |y: f32, k: u32, size: f32| -> [Vec3; 6] {
        core::array::from_fn(|i| {
            let a = i as f32 / 6.0 * TAU;
            let r = (0.72 + 0.26 * hash(seed * 31 + k * 7 + i as u32)) * size;
            Vec3::new(a.cos() * r * half.x, y, a.sin() * r * half.z)
        })
    };
    // (The ends match from piece to piece: the same `k`.)
    let rows: Vec<[Vec3; 6]> = if flora == Flora::Palm {
        // Each year's growth flares out over the last.
        let rings = (half.y * 2.0 / 0.5).round().max(1.0) as u32;
        let step = half.y * 2.0 / rings as f32;
        (0..rings)
            .flat_map(|i| {
                let y = -half.y + i as f32 * step;
                [ring(y, 0, 0.62), ring(y + step * 0.8, 0, 0.84)]
            })
            .chain([ring(half.y, 0, 0.62)])
            .collect()
    } else {
        vec![ring(-half.y, 0, 1.0), ring(-half.y * 0.2, 1, 1.0), ring(half.y * 0.5, 2, 1.0), ring(half.y, 0, 1.0)]
    };
    let bark = match flora {
        Flora::Plum => Vec3::new(0.38, 0.30, 0.31),
        Flora::Palm => Vec3::new(0.52, 0.43, 0.33),
        Flora::Pine => Vec3::new(0.29, 0.23, 0.20),
    };
    for (r, w) in rows.windows(2).enumerate() {
        for i in 0..6 {
            let j = (i + 1) % 6;
            let bark = bark * (0.85 + 0.3 * hash(seed + (r * 6 + i) as u32 * 13));
            let inside = Vec3::Y * (w[0][0].y + w[1][0].y) / 2.0;
            out.tri([w[0][i], w[1][i], w[1][j]], inside, |_| bark);
            out.tri([w[0][i], w[1][j], w[0][j]], inside, |_| bark);
        }
    }
    out.mesh()
}

/// A tree's crown, origin at the top of the trunk.
pub fn crown_mesh(flora: Flora, seed: u32) -> Mesh {
    match flora {
        Flora::Plum => umbrella(seed),
        Flora::Palm => fronds(seed),
        Flora::Pine => boughs(seed),
    }
}

/// Broad flat umbrellas of plum-coloured leaf.
fn umbrella(seed: u32) -> Mesh {
    let mut out = Builder::default();
    let r = |k: u32| hash(seed.wrapping_mul(977).wrapping_add(k));
    let big = 2.7 + 0.9 * r(0);
    let turn = r(1) * TAU;
    let mut heads = vec![(Vec3::new(0.0, 0.5, 0.0), Vec3::new(big, 1.15, big))];
    for i in 0..3 {
        let a = turn + i as f32 * 2.1 + r(10 + i) * 0.7;
        let size = big * (0.42 + 0.2 * r(20 + i));
        let up = -0.35 + 1.5 * r(30 + i);
        heads.push((Vec3::new(a.cos(), 0.0, a.sin()) * big * 0.75 + Vec3::Y * up, Vec3::new(size, 0.75, size)));
    }
    let hue = r(40);
    for (i, (at, size)) in heads.into_iter().enumerate() {
        for (k, t) in lump(1, seed.wrapping_mul(13) + i as u32, -0.35).into_iter().enumerate() {
            let shade = 0.86 + 0.28 * hash(seed + i as u32 * 400 + k as u32);
            let top = Vec3::new(0.60, 0.26, 0.47).lerp(Vec3::new(0.47, 0.25, 0.54), hue);
            let under = Vec3::new(0.32, 0.16, 0.30);
            out.tri(t.map(|p| at + p * size), at, |n| under.lerp(top, (n.y * 0.7 + 0.5).clamp(0.0, 1.0)) * shade);
        }
    }
    out.mesh()
}

/// Two rounds of long leaves arching up, out and over, each folded along its spine; and coconuts.
fn fronds(seed: u32) -> Mesh {
    let mut out = Builder::default();
    let r = |k: u32| hash(seed.wrapping_mul(977).wrapping_add(k));
    // The whole crown leans a little, as if the wind had been at it.
    let lean = Vec3::new(r(1) - 0.5, 0.0, r(2) - 0.5) * 0.5;
    const JOINTS: usize = 6;
    for i in 0..13u32 {
        let upper = i >= 8;
        let count = if upper { 5.0 } else { 8.0 };
        let a = (i as f32 + if upper { 0.5 } else { 0.0 } + 0.5 * r(10 + i)) / count * TAU;
        let (dir, side) = (Vec3::new(a.cos(), 0.0, a.sin()), Vec3::new(-a.sin(), 0.0, a.cos()));
        let long = if upper { 2.7 } else { 3.5 } * (0.85 + 0.3 * r(30 + i));
        let (rise, droop) = if upper { (2.1, 2.0) } else { (1.0, 2.1) };
        let droop = droop * (0.85 + 0.3 * r(50 + i));
        let spine = |t: f32| dir * long * (t - 0.18 * t * t * t) + lean * t + Vec3::Y * (0.1 + rise * t - (rise + droop * 0.55) * t * t);
        // Widest a third of the way out.
        let wide = |t: f32| 0.10 + 0.52 * (t * 3.0).min(1.0) * (1.0 - t).powf(0.7);
        let hue = r(70 + i);
        let leaf = Vec3::new(0.27, 0.50, 0.17).lerp(Vec3::new(0.42, 0.55, 0.20), hue);
        for j in 0..JOINTS {
            let (t0, t1) = (j as f32 / JOINTS as f32, (j + 1) as f32 / JOINTS as f32);
            let (p0, p1) = (spine(t0), spine(t1));
            for s in [-1.0, 1.0] {
                // (The leaflets hang from the spine, and end in teeth.)
                let edge = |p: Vec3, t: f32| p + (side * s + Vec3::NEG_Y * 0.45) * wide(t);
                let (e0, e1) = (edge(p0, t0), edge(p1, t1));
                let tooth = edge(p0.lerp(p1, 0.55), t0) + dir * 0.12;
                let shade = 0.85 + 0.25 * hash(seed + i * 40 + j as u32 * 3);
                for (inside, dark) in [(Vec3::NEG_Y * 50.0, 1.0), (Vec3::Y * 50.0, 0.85)] {
                    out.tri([p0, p1, tooth], inside, |_| leaf * shade * dark);
                    out.tri([p0, tooth, e0], inside, |_| leaf * shade * dark * 0.92);
                    out.tri([p1, e1, tooth], inside, |_| leaf * shade * dark * 0.86);
                }
            }
        }
    }
    for i in 0..4 {
        let a = i as f32 * 1.7 + r(90);
        let at = Vec3::new(a.cos() * 0.42, -0.12, a.sin() * 0.42);
        for t in lump(1, i + 3, -2.0) {
            out.tri(t.map(|p| at + p * 0.21), at, |_| Vec3::new(0.36, 0.26, 0.15));
        }
    }
    out.mesh()
}

/// Tiers of dark needles, from well below the top of the trunk to a spike above it, all swept the
/// way the wind blows.
fn boughs(seed: u32) -> Mesh {
    let mut out = Builder::default();
    let r = |k: u32| hash(seed.wrapping_mul(977).wrapping_add(k));
    const SIDES: usize = 9;
    let tiers = 5;
    let wind = Vec3::new(1.0, 0.0, 0.45);
    let big = 2.3 + 0.5 * r(0);
    for i in 0..tiers {
        let t = i as f32 / (tiers - 1) as f32;
        let wide = big * (1.0 - 0.74 * t);
        let (low, high) = (-2.6 + 4.7 * t, -2.6 + 4.7 * t + 2.3 - 0.6 * t);
        let sweep = |y: f32| wind * 0.028 * (y + 3.2).powi(2);
        let tip = Vec3::Y * high + sweep(high);
        let turn = r(10 + i) * TAU;
        let rim: Vec<Vec3> = (0..SIDES)
            .map(|k| {
                let a = turn + k as f32 / SIDES as f32 * TAU;
                let out = Vec3::new(a.cos(), 0.0, a.sin());
                // Longer to leeward; ragged.
                let reach = wide * (0.72 + 0.40 * hash(seed * 7 + i * 50 + k as u32)) * (1.0 + 0.22 * out.dot(wind));
                let y = low + 0.45 * hash(seed * 5 + i * 60 + k as u32);
                out * reach + Vec3::Y * y + sweep(y)
            })
            .collect();
        let heart = Vec3::Y * (low + 0.75) + sweep(low);
        for k in 0..SIDES {
            let (a, b) = (rim[k], rim[(k + 1) % SIDES]);
            let shade = 0.82 + 0.36 * hash(seed + i * 30 + k as u32);
            let green = Vec3::new(0.18, 0.33, 0.27).lerp(Vec3::new(0.25, 0.38, 0.28), t);
            out.tri([a, b, tip], heart, |_| green * shade);
            out.tri([a, b, heart], tip, |_| green * shade * 1.05);
        }
    }
    out.mesh()
}

/// A low clump of blades, origin on the ground: fleshy and pink-tipped, green ferns, or heather.
pub fn plant_mesh(flora: Flora, seed: u32) -> Mesh {
    let mut out = Builder::default();
    let r = |k: u32| hash(seed.wrapping_mul(613).wrapping_add(k));
    let (blades, thin, dark, light, tips) = match flora {
        Flora::Plum => (6, 1.0, Vec3::new(0.26, 0.46, 0.40), Vec3::new(0.40, 0.46, 0.28), Vec3::new(0.72, 0.34, 0.46)),
        Flora::Palm => (7, 1.0, Vec3::new(0.22, 0.44, 0.17), Vec3::new(0.40, 0.52, 0.22), Vec3::new(0.62, 0.66, 0.28)),
        Flora::Pine => (9, 0.55, Vec3::new(0.27, 0.31, 0.22), Vec3::new(0.38, 0.31, 0.21), Vec3::new(0.50, 0.29, 0.36)),
    };
    // Now and then a tropical clump is in flower.
    let tips = if flora == Flora::Palm && r(5) < 0.2 { Vec3::new(0.94, 0.42, 0.50) } else { tips };
    let blades = blades + (r(0) * 4.0) as u32;
    let green = dark.lerp(light, r(1));
    for i in 0..blades {
        let a = (i as f32 + r(10 + i) * 0.7) / blades as f32 * TAU;
        let (dir, side) = (Vec3::new(a.cos(), 0.0, a.sin()), Vec3::new(-a.sin(), 0.0, a.cos()));
        let tall = PLANT_HEIGHT * (0.55 + 0.45 * r(30 + i));
        let wide = (0.07 + 0.05 * r(50 + i)) * thin;
        let (root, mid, tip) = (dir * 0.05, dir * tall * 0.45 + Vec3::Y * tall * 0.75, dir * tall * 1.05 + Vec3::Y * tall);
        let shade = 0.8 + 0.4 * r(70 + i);
        // Two-sided: the same blade facing up and facing down.
        for inside in [Vec3::NEG_Y * 9.0, Vec3::Y * 9.0] {
            out.tri([root - side * wide * 0.5, root + side * wide * 0.5, mid + side * wide], inside, |_| green * shade * 0.8);
            out.tri([root - side * wide * 0.5, mid + side * wide, mid - side * wide], inside, |_| green * shade);
            out.tri([mid - side * wide, mid + side * wide, tip], inside, |_| green.lerp(tips, 0.75) * shade);
        }
    }
    out.mesh()
}

/// Where the undergrowth goes: round the feet of trees and boulders, and in patches out in the
/// open; off roads, water, steep ground, buildings and flags. (position, size, seed)
pub fn undergrowth(blocks: &[Block]) -> Vec<(Vec3, f32, u32)> {
    let map = shared::map::map();
    let mut out = Vec::new();
    let mut place = |x: f32, z: f32, seed: u32| {
        let (y, n) = crate::effects::facet(x, z);
        let near = |cx: f32, cz: f32, r: f32| (x - cx).hypot(z - cz) < r;
        let on_road = map.features.iter().any(|f| on_road(f, Vec2::new(x, z)));
        if n.y < 0.86
            || on_road
            || x.abs().max(z.abs()) > map.half_size - 28.0
            || shared::terrain::water_level(x, z).is_some()
            || map.points.iter().any(|p| near(p.x, p.z, p.radius + 1.0))
            || map.vehicles.iter().any(|v| near(v.x, v.z, 7.0))
            || near(map.test_range.x, map.test_range.z, map.test_range.radius)
            || blocks.iter().any(|b| (x - b.center.x).abs() < b.half_size.x + 0.3 && (z - b.center.z).abs() < b.half_size.z + 0.3 && b.bottom() < y + 1.0)
        {
            return;
        }
        out.push((Vec3::new(x, y - 0.03, z), 0.7 + 0.3 * hash(seed + 3), seed));
    };
    let mut around = |x: f32, z: f32, from: f32, spread: f32, count: u32, seed: u32| {
        for i in 0..count {
            let k = seed.wrapping_add(i * 11);
            let (a, d) = (hash(k) * TAU, from + spread * hash(k + 1));
            place(x + a.cos() * d, z + a.sin() * d, k);
        }
    };
    for (i, b) in blocks.iter().enumerate() {
        let on_ground = b.bottom() < shared::terrain::height(b.center.x, b.center.z);
        let seed = i as u32 * 131;
        match b.palette {
            PALETTE_TRUNK if on_ground => around(b.center.x, b.center.z, 0.7, 2.2, 8, seed),
            PALETTE_ROCK if on_ground && b.half_size.y > 0.5 => around(b.center.x, b.center.z, b.half_size.x, 1.2, 4, seed),
            _ => {}
        }
    }
    // (The same density of patches on dry land whatever share of the map is sea.)
    let patches = if map.terrain.sea_level.is_some() { 240u32 } else { 70 };
    for i in 0..patches {
        let k = 50_000 + i * 97;
        let spread = map.half_size - 30.0;
        around((hash(k) * 2.0 - 1.0) * spread, (hash(k + 1) * 2.0 - 1.0) * spread, 0.0, 3.0, 9, k + 2);
    }
    out
}

fn on_road(f: &shared::map::Feature, p: Vec2) -> bool {
    let shared::map::Feature::Road { points, width, .. } = f else {
        return false;
    };
    points.windows(2).any(|w| {
        let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        p.distance(a.lerp(b, t)) < width * 0.5 + 0.8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lowest_and_highest(mesh: &Mesh) -> (f32, f32) {
        let ps = mesh.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).unwrap();
        ps.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])))
    }

    #[test]
    fn leaves_hide_nobody() {
        for (map, json) in shared::map::MAPS {
            let flora = crate::look::of_map(map).flora;
            let map = shared::map::parse(json).unwrap();
            let shortest = map.structures.iter().filter(|s| s.kind == shared::map::StructureKind::Tree).map(|t| t.h).fold(f32::MAX, f32::min);
            assert!(shortest < 100.0, "no trees on {}", map.name);
            for seed in 0..200 {
                let (low, _) = lowest_and_highest(&crown_mesh(flora, seed));
                // (Trunks are rooted 0.4 m down.)
                assert!(shortest - 0.4 + low > CROWN_CLEAR, "{}: a crown hangs {} m over the ground", map.name, shortest - 0.4 + low);
                assert!(lowest_and_highest(&plant_mesh(flora, seed)).1 <= PLANT_HEIGHT + 1e-3);
            }
        }
    }

    #[test]
    fn trunks_stay_inside_their_block() {
        let half = Vec3::new(0.45, 2.0, 0.45);
        for flora in [Flora::Plum, Flora::Palm, Flora::Pine] {
            for seed in 0..50 {
                for p in trunk_mesh(flora, half, seed).attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).unwrap() {
                    assert!((Vec3::from(*p).abs() - half).max_element() < 1e-3);
                }
            }
        }
    }
}

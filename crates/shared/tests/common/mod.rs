//! Checks every map must pass, run once per map from `maps_<id>.rs` (each test file is its own
//! process, and a process has one map: `shared::map::select` comes first in every test).

use bevy::prelude::*;
use shared::map::{Symmetry, map};
use shared::terrain::{grid, water_level};

/// Choose the map for this test process (every test calls it; the first one wins, the rest agree).
pub fn select(id: &str) {
    shared::map::select(id).unwrap();
}

/// Dry ground (or at most ankle deep) at a spot.
fn dry(x: f32, z: f32) -> bool {
    grid().water_depth(x, z) < 0.3
}

/// The points, vehicle spawns, structures (but bridges), supplies and test range are all on land.
pub fn everything_stands_on_land() {
    let m = map();
    for p in &m.points {
        assert!(dry(p.x, p.z), "point {} is in the water", p.name);
    }
    for v in &m.vehicles {
        assert!(dry(v.x, v.z), "the {:?} at ({}, {}) spawns in the water", v.kind, v.x, v.z);
    }
    for s in m.structures.iter().filter(|s| s.kind != shared::map::StructureKind::Bridge && s.kind != shared::map::StructureKind::Rocks) {
        assert!(dry(s.x, s.z), "the {} at ({}, {}) is in the water", s.kind, s.x, s.z);
    }
    for s in &m.supplies {
        assert!(dry(s.x, s.z), "the {:?} at ({}, {}) is in the water", s.kind, s.x, s.z);
    }
    let t = m.test_range;
    assert!(t.radius > 0.0 && dry(t.x, t.z), "the test range is in the water");
}

/// Everything about one side has its mirror image on the other (a fair map).
pub fn the_map_is_symmetric() {
    let m = map();
    let mirror = |x: f32, z: f32| match m.terrain.symmetry {
        Symmetry::Point => (-x, -z),
        Symmetry::MirrorX => (-x, z),
        Symmetry::None => (x, z),
    };
    if m.terrain.symmetry == Symmetry::None {
        return;
    }
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
    for s in &m.structures {
        let at = mirror(s.x, s.z);
        assert!(
            m.structures.iter().any(|o| o.kind == s.kind && near((o.x, o.z), at) && o.seed == s.seed),
            "the {} at ({}, {}) has no mirror image at {at:?}",
            s.kind,
            s.x,
            s.z
        );
    }
    for v in &m.vehicles {
        let at = mirror(v.x, v.z);
        assert!(m.vehicles.iter().any(|o| o.kind == v.kind && near((o.x, o.z), at)), "the {:?} at ({}, {}) has no mirror image", v.kind, v.x, v.z);
    }
    for s in &m.supplies {
        let at = mirror(s.x, s.z);
        assert!(m.supplies.iter().any(|o| o.kind == s.kind && near((o.x, o.z), at)), "the {:?} at ({}, {}) has no mirror image", s.kind, s.x, s.z);
    }
}

/// A round starts the same for both teams: the same seed gives matching spots round each base (one
/// team's were once by its gunship and the other's by its tank, every round).
pub fn both_teams_start_in_matching_spots() {
    use shared::conquest::{Team, home_point, points, spawn_spot};
    let [cobalt, ember] = [Team::Cobalt, Team::Ember].map(|t| points()[home_point(t)]);
    for seed in 0..12 {
        let (a, b) = (spawn_spot(&cobalt, seed), spawn_spot(&ember, seed));
        let mirrored = match map().terrain.symmetry {
            Symmetry::Point => Vec3::new(-a.x, a.y, -a.z),
            Symmetry::MirrorX => Vec3::new(-a.x, a.y, a.z),
            Symmetry::None => return,
        };
        assert!(mirrored.distance(b) < 0.3, "seed {seed}: Cobalt starts at {a}, Ember at {b}");
    }
}

/// The land stays clear of the edge of the playable area (the sea, or the hills, run on past it):
/// no flat cut-off coast against the invisible wall.
pub fn the_land_stops_short_of_the_edge() {
    let m = map();
    if m.terrain.sea_level.is_none() {
        return;
    }
    let half = m.half_size - 4.0;
    for i in 0..=100 {
        let t = -half + 2.0 * half * i as f32 / 100.0;
        for (x, z) in [(t, -half), (t, half), (-half, t), (half, t)] {
            assert!(water_level(x, z).is_some(), "land at the edge, ({x}, {z})");
        }
    }
}

/// The level builds, with its blocks inside the playable area.
pub fn the_level_builds() {
    let blocks = shared::level::blocks();
    assert!(!blocks.is_empty());
    let half = map().half_size;
    for b in &blocks {
        assert!(b.center.x.abs() < half && b.center.z.abs() < half, "a block outside the map: {}", b.center);
    }
    let _ = Vec3::ZERO;
}

/// Reefs (lands whose top is within a metre of the sea) can be waded all along: a swim in the
/// middle of one once sent a whole team the long way round.
pub fn reefs_can_be_waded() {
    let m = map();
    let Some(sea) = m.terrain.sea_level else { return };
    for f in &m.features {
        let shared::map::Feature::Land { points, height, .. } = f else { continue };
        if m.terrain.base + height > sea + 1.0 {
            continue;
        }
        for w in points.windows(2) {
            let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
            let steps = (a.distance(b) / 2.0).ceil() as usize;
            for k in 0..=steps {
                let p = a.lerp(b, k as f32 / steps as f32);
                let depth = grid().water_depth(p.x, p.y);
                assert!(depth < shared::terrain::SWIM_DEPTH * 0.9, "the reef from {a} to {b} is {depth:.1} m deep at {p}");
            }
        }
    }
}

/// Someone wading along a reef has cover from people off to either side (`share`: the fraction
/// of sightlines, from 25 and 45 m away on both sides at every 2 m along it, that are blocked).
/// The ends, where the reef comes ashore, don't count.
pub fn reefs_have_cover(share: f32) {
    let m = map();
    let Some(sea) = m.terrain.sea_level else { return };
    let blocks = shared::level::blocks();
    let blocks: Vec<&shared::level::Block> = blocks.iter().collect();
    for f in &m.features {
        let shared::map::Feature::Land { points, height, .. } = f else { continue };
        if m.terrain.base + height > sea + 1.0 {
            continue;
        }
        let (mut blocked, mut total) = (0, 0);
        for w in points.windows(2) {
            let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
            let along = (b - a).normalize();
            let side = along.perp();
            let steps = (a.distance(b) / 2.0).ceil() as usize;
            for k in 0..=steps {
                let p = a.lerp(b, k as f32 / steps as f32);
                if p.distance(a) < 14.0 || p.distance(b) < 14.0 {
                    continue;
                }
                let me = Vec3::new(p.x, grid().height(p.x, p.y), p.y);
                for d in [25.0, -25.0, 45.0, -45.0] {
                    let o = p + side * d;
                    let them = Vec3::new(o.x, grid().height(o.x, o.y).max(sea), o.y);
                    total += 1;
                    if !shared::analysis::can_see(grid(), &blocks, them, me) {
                        blocked += 1;
                    }
                }
            }
        }
        let got = blocked as f32 / total.max(1) as f32;
        println!("reef {:?}: {:.0}% of sightlines blocked", points, got * 100.0);
        assert!(got >= share, "the reef {points:?} is too open: {:.0}% of sightlines blocked", got * 100.0);
    }
}

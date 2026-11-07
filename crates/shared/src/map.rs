//! The map, loaded from a data file (`maps/highlands.json`) compiled into both server and client,
//! so they always agree on it.
//!
//! The file describes the terrain's shape (a seeded noise heightfield), the control points, vehicle
//! spawns, structures (the tower, bunkers, walls) and how many crates to scatter. Everything
//! derived from it (terrain heights, level blocks) is computed once on first use.

use crate::conquest::Team;
use crate::vehicle::Vehicle;
use bevy::prelude::*;
use serde::Deserialize;
use std::sync::OnceLock;

const MAP_JSON: &str = include_str!("../maps/highlands.json");

#[derive(Deserialize, Debug)]
pub struct MapDef {
    pub name: String,
    /// The playable area is `[-half_size, half_size]` on X and Z.
    pub half_size: f32,
    pub terrain: TerrainDef,
    pub points: Vec<PointJson>,
    pub vehicles: Vec<VehicleJson>,
    pub structures: Vec<StructureJson>,
    pub crates: CratesDef,
    /// A flat, empty area (no structures or crates) used by tests.
    pub test_range: Circle,
}

#[derive(Deserialize, Debug)]
pub struct TerrainDef {
    pub seed: u32,
    /// Height range of the hills, in metres (roughly ±amplitude).
    pub amplitude: f32,
    /// Size of the largest hills, in metres.
    pub scale: f32,
    pub octaves: u32,
    /// How high the ground rises at the map's edge, and over what distance.
    pub edge_rise: f32,
    pub edge_width: f32,
    /// Grid spacing for the heightfield, in metres.
    pub cell: f32,
}

#[derive(Deserialize, Debug)]
pub struct PointJson {
    pub name: char,
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub height: f32,
    pub home: Option<Team>,
    /// Where the flag stands, above the ground (e.g. on top of the tower).
    pub flag_height: f32,
}

#[derive(Deserialize, Debug)]
pub struct VehicleJson {
    pub kind: Vehicle,
    pub x: f32,
    pub z: f32,
    /// Degrees; 0 faces -Z, -90 faces +X.
    pub yaw: f32,
}

#[derive(Deserialize, Debug)]
pub struct StructureJson {
    /// "tower", "bunker" or "wall".
    pub kind: String,
    pub x: f32,
    pub z: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    #[serde(default)]
    pub d: f32,
}

impl StructureJson {
    /// Radius of ground to flatten under it.
    pub fn footprint(&self) -> f32 {
        match self.kind.as_str() {
            "tower" => 16.0,
            "bunker" => 9.0,
            _ => self.w.max(self.d) * 0.5 + 2.0,
        }
    }
}

#[derive(Deserialize, Debug)]
pub struct CratesDef {
    pub count: u32,
    pub seed: u32,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Circle {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
}

pub fn map() -> &'static MapDef {
    static MAP: OnceLock<MapDef> = OnceLock::new();
    MAP.get_or_init(|| {
        let map: MapDef = serde_json::from_str(MAP_JSON).expect("maps/highlands.json is invalid");
        assert_eq!(map.points.len(), crate::conquest::POINT_COUNT, "the map must have exactly 5 control points");
        map
    })
}

/// Half the width of the playable area.
pub fn arena_half() -> f32 {
    map().half_size
}

/// The middle of the flat, empty test range, on the ground.
pub fn test_range() -> Vec3 {
    let c = map().test_range;
    Vec3::new(c.x, crate::terrain::height(c.x, c.z), c.z)
}

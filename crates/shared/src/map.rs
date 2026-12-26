//! The map, loaded from a data file (`maps/*.json`, listed in [`MAPS`]) compiled into both server
//! and client. Which one is chosen once at startup ([`select`], the `--map` option; Highlands
//! otherwise), before anything asks for it; the server tells clients its map (`MapName` on the
//! match entity) and a client on a different one restarts on the right one.
//!
//! The file describes the terrain's shape (a seeded noise heightfield shaped by designed
//! [`Feature`]s: ridges, trenches, plateaus, roads), the control points, vehicle spawns,
//! structures (tower, bunkers, walls, ruins, sandbags, rocks) and how many crates to scatter.
//! Everything derived from it (terrain heights, level blocks) is computed once on first use; the
//! `*_in` / `build` functions in `terrain`, `level` and `conquest` do the same for any `MapDef`
//! (the map editor uses those).

use crate::conquest::Team;
use crate::vehicle::Vehicle;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const MAP_JSON: &str = include_str!("../maps/highlands.json");

/// Every map: (id, file). The first is the default.
pub const MAPS: &[(&str, &str)] = &[
    ("highlands", MAP_JSON),
    ("atoll", include_str!("../maps/atoll.json")),
    ("narrows", include_str!("../maps/narrows.json")),
];

static SELECTED: OnceLock<&'static str> = OnceLock::new();

/// Replicated on the match entity: the id of the map the server is running, so a client that
/// started on another one can tell (and restart on this one).
#[derive(bevy::prelude::Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MapName(pub String);

/// Choose the map (by id) for this process. Must come before anything uses it; choosing the one
/// already in use is fine.
pub fn select(id: &str) -> Result<(), String> {
    let Some(&(id, _)) = MAPS.iter().find(|(m, _)| *m == id) else {
        let ids: Vec<&str> = MAPS.iter().map(|(m, _)| *m).collect();
        return Err(format!("no map called {id:?} (there's {})", ids.join(", ")));
    };
    let chosen = *SELECTED.get_or_init(|| id);
    if chosen == id { Ok(()) } else { Err(format!("the map is already {chosen}")) }
}

/// The id of the map in use.
pub fn selected() -> &'static str {
    SELECTED.get_or_init(|| MAPS[0].0)
}

/// A map's file, by id.
pub fn map_json(id: &str) -> Option<&'static str> {
    MAPS.iter().find(|(m, _)| *m == id).map(|(_, json)| *json)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MapDef {
    pub name: String,
    /// The playable area is `[-half_size, half_size]` on X and Z.
    pub half_size: f32,
    pub terrain: TerrainDef,
    /// Designed landforms on top of the noise.
    #[serde(default)]
    pub features: Vec<Feature>,
    pub points: Vec<PointJson>,
    pub vehicles: Vec<VehicleJson>,
    pub structures: Vec<StructureJson>,
    /// Ammo crates, health packs and vehicle rearm pads.
    #[serde(default)]
    pub supplies: Vec<SupplyJson>,
    pub crates: CratesDef,
    /// A flat, empty area (no structures or crates) used by tests.
    pub test_range: Circle,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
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
    /// Make the hills the same for both teams.
    #[serde(default, skip_serializing_if = "Symmetry::is_none")]
    pub symmetry: Symmetry,
    /// Sea level: ground below it is ocean. With a negative `edge_rise` (the edge falls away) this
    /// makes an island.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sea_level: Option<f32>,
    /// Added to the hills everywhere: with a sea, a negative base puts the sea floor down there
    /// and [`Feature::Land`] raises the land out of it.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub base: f32,
    /// Ridges and hills (plateaus with a `ramp`) only lift dry land, not the sea floor: big hills
    /// on an island keep its coastline (they end in bluffs at the water) instead of filling in
    /// the lagoon. Needs a `sea_level`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dry_hills: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Symmetry {
    #[default]
    None,
    /// Rotationally symmetric about the centre: (x, z) matches (-x, -z).
    Point,
    /// Mirrored left to right: (x, z) matches (-x, z).
    MirrorX,
}

impl Symmetry {
    pub fn is_none(&self) -> bool {
        *self == Symmetry::None
    }
}

/// A designed landform. Paths are lists of `[x, z]` points.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Feature {
    /// A raised ridge along a path: blocks sightlines and separates lanes. Rounded profile,
    /// `width` across at the base.
    Ridge { points: Vec<[f32; 2]>, width: f32, height: f32 },
    /// A sunken channel along a path: a trench or dry river bed, cover from the sides.
    Trench { points: Vec<[f32; 2]>, width: f32, depth: f32 },
    /// A level area raised (or, with a negative height, sunk) relative to the ground at its centre,
    /// its edge sloping back to the ground over `ramp` metres (a long ramp makes a hill vehicles
    /// can drive up: keep `height / ramp` under about 0.2).
    Plateau {
        x: f32,
        z: f32,
        radius: f32,
        height: f32,
        #[serde(default = "default_ramp", skip_serializing_if = "is_default_ramp")]
        ramp: f32,
    },
    /// A track: the ground is levelled across it, so vehicles can run along it.
    Road { points: Vec<[f32; 2]>, width: f32 },
    /// Water in a channel along a path: too deep to wade (you swim, and drown if you stay in),
    /// except at `fords`, shallow crossings near the given points. Hover vehicles skim over it.
    River {
        points: Vec<[f32; 2]>,
        width: f32,
        depth: f32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fords: Vec<[f32; 2]>,
    },
    /// A round body of water (a pond or lake), `depth` deep in the middle with sloping shores.
    Lake { x: f32, z: f32, radius: f32, depth: f32 },
    /// Land raised `height` above the terrain's `base` along a path, `width` across, with a
    /// beach `shore` metres wide sloping down to the sea floor: how an island or a coast is drawn
    /// in any shape. Where lands overlap, the highest wins (they don't add up). A low one makes
    /// a reef you can wade across.
    Land { points: Vec<[f32; 2]>, width: f32, height: f32, shore: f32 },
}

/// A plateau's edge unless it says otherwise: steep, a step up onto a mesa.
pub const DEFAULT_RAMP: f32 = 8.0;

fn default_ramp() -> f32 {
    DEFAULT_RAMP
}

fn is_default_ramp(r: &f32) -> bool {
    *r == DEFAULT_RAMP
}

impl Feature {
    pub fn name(&self) -> &'static str {
        match self {
            Feature::Ridge { .. } => "ridge",
            Feature::Trench { .. } => "trench",
            Feature::Plateau { .. } => "plateau",
            Feature::Road { .. } => "road",
            Feature::River { .. } => "river",
            Feature::Lake { .. } => "lake",
            Feature::Land { .. } => "land",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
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

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct VehicleJson {
    pub kind: Vehicle,
    pub x: f32,
    pub z: f32,
    /// Degrees; 0 faces -Z, -90 faces +X.
    pub yaw: f32,
}

/// What a structure is (in the map file, the name in lower case). The first nine are the building
/// set (see `level.rs`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    /// Two storeys and a roof.
    #[default]
    House,
    /// A walled yard.
    Compound,
    /// A one-storey prefab.
    Hab,
    /// A warehouse with shelving and a mezzanine.
    Depot,
    /// Drive through, with catwalks.
    Hangar,
    /// A yard of shipping containers.
    Containers,
    /// A checkpoint over a road.
    Gatehouse,
    /// A comms mast with a lookout platform.
    Mast,
    Pillbox,
    Tower,
    Bunker,
    Wall,
    /// A low wall.
    Sandbags,
    /// Broken walls round a `w` x `d` footprint.
    Ruin,
    /// A cluster of boulders within `w` metres.
    Rocks,
    /// A deck `w` x `d` over water, spanning the longer side, with railings.
    Bridge,
    /// A tall tree (`h` to the crown): only its trunk is solid; the crown's well overhead.
    Tree,
}

impl StructureKind {
    pub const ALL: [StructureKind; 17] = [
        StructureKind::House,
        StructureKind::Compound,
        StructureKind::Hab,
        StructureKind::Depot,
        StructureKind::Hangar,
        StructureKind::Containers,
        StructureKind::Gatehouse,
        StructureKind::Mast,
        StructureKind::Pillbox,
        StructureKind::Tower,
        StructureKind::Bunker,
        StructureKind::Wall,
        StructureKind::Sandbags,
        StructureKind::Ruin,
        StructureKind::Rocks,
        StructureKind::Bridge,
        StructureKind::Tree,
    ];

    /// As in the map file.
    pub fn name(self) -> &'static str {
        match self {
            StructureKind::House => "house",
            StructureKind::Compound => "compound",
            StructureKind::Hab => "hab",
            StructureKind::Depot => "depot",
            StructureKind::Hangar => "hangar",
            StructureKind::Containers => "containers",
            StructureKind::Gatehouse => "gatehouse",
            StructureKind::Mast => "mast",
            StructureKind::Pillbox => "pillbox",
            StructureKind::Tower => "tower",
            StructureKind::Bunker => "bunker",
            StructureKind::Wall => "wall",
            StructureKind::Sandbags => "sandbags",
            StructureKind::Ruin => "ruin",
            StructureKind::Rocks => "rocks",
            StructureKind::Bridge => "bridge",
            StructureKind::Tree => "tree",
        }
    }
}

impl core::fmt::Display for StructureKind {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct StructureJson {
    pub kind: StructureKind,
    pub x: f32,
    pub z: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    #[serde(default)]
    pub d: f32,
    /// For generated structures (ruins, rocks): varies the layout.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u32,
    /// Quarter turns (anticlockwise seen from above; 2 = half a turn, which is how a structure's
    /// mirror image on a point-symmetric map is turned). `w` and `d` are before turning. Not for
    /// ruins, rocks or bridges.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub rot: u8,
    /// Built already wrecked: upper floors and roof mostly gone, walls broken down to stubs.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ruined: bool,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl StructureJson {
    /// Width and depth (before turning), with each building's defaults filled in.
    pub fn size(&self) -> (f32, f32) {
        let (w, d) = match self.kind {
            StructureKind::House => (14.0, 10.0),
            StructureKind::Compound => (30.0, 26.0),
            StructureKind::Hab => (12.0, 5.0),
            StructureKind::Depot => (22.0, 16.0),
            StructureKind::Hangar => (26.0, 18.0),
            StructureKind::Containers => (24.0, 18.0),
            StructureKind::Gatehouse => (22.0, 10.0),
            StructureKind::Mast => (6.0, 6.0),
            StructureKind::Pillbox => (7.0, 6.0),
            StructureKind::Tower => (6.0, 18.0),
            StructureKind::Bunker => (8.0, 12.0),
            StructureKind::Tree => (1.0, 1.0),
            StructureKind::Wall | StructureKind::Sandbags | StructureKind::Ruin | StructureKind::Rocks | StructureKind::Bridge => (0.0, 0.0),
        };
        (if self.w > 0.0 { self.w } else { w }, if self.d > 0.0 { self.d } else { d })
    }

    /// Size along world X and Z, once turned.
    pub fn extent(&self) -> (f32, f32) {
        let (w, d) = self.size();
        if self.rot % 2 == 1 { (d, w) } else { (w, d) }
    }

    /// Radius of ground to flatten under it.
    pub fn footprint(&self) -> f32 {
        match self.kind {
            StructureKind::Tower => 16.0,
            StructureKind::Bunker => 9.0,
            StructureKind::Rocks => self.w + 1.0,
            // The building set: out to the corners.
            StructureKind::Hab | StructureKind::Depot | StructureKind::Hangar | StructureKind::Containers | StructureKind::Gatehouse | StructureKind::Mast | StructureKind::Pillbox => {
                let (w, d) = self.size();
                w.hypot(d) * 0.5 + 1.0
            }
            _ => {
                let (w, d) = self.size();
                w.max(d) * 0.5 + 2.0
            }
        }
    }
}

/// Something to resupply from. Ammo crates and pads serve whichever team holds the nearest
/// control point; health packs are for anyone.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SupplyJson {
    pub kind: SupplyKind,
    pub x: f32,
    pub z: f32,
    /// Roughly how far above the ground (e.g. 3.2 for a house's first floor): it rests on
    /// whatever floor is below that.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub h: f32,
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SupplyKind {
    /// Stand by it to refill your spare magazines and grenades / charges.
    Ammo,
    /// Walk over it to heal; it comes back after a while.
    Medkit,
    /// A bigger heal that takes longer to come back.
    BigMedkit,
    /// Park a vehicle on it to rearm and slowly repair.
    Pad,
}

impl SupplyKind {
    pub const ALL: [SupplyKind; 4] = [SupplyKind::Ammo, SupplyKind::Medkit, SupplyKind::BigMedkit, SupplyKind::Pad];

    pub fn name(self) -> &'static str {
        match self {
            SupplyKind::Ammo => "ammo crate",
            SupplyKind::Medkit => "health pack",
            SupplyKind::BigMedkit => "big health pack",
            SupplyKind::Pad => "vehicle pad",
        }
    }

    pub fn is_medkit(self) -> bool {
        matches!(self, SupplyKind::Medkit | SupplyKind::BigMedkit)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CratesDef {
    pub count: u32,
    pub seed: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct Circle {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
}

pub fn map() -> &'static MapDef {
    static MAP: OnceLock<MapDef> = OnceLock::new();
    MAP.get_or_init(|| {
        let id = selected();
        parse(map_json(id).unwrap()).unwrap_or_else(|e| panic!("maps/{id}.json is invalid: {e}"))
    })
}

/// Read and check a map file.
pub fn parse(json: &str) -> Result<MapDef, String> {
    let map: MapDef = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if map.points.len() != crate::conquest::POINT_COUNT {
        return Err(format!("the map must have exactly {} control points", crate::conquest::POINT_COUNT));
    }
    for team in [crate::conquest::Team::Cobalt, crate::conquest::Team::Ember] {
        if map.points.iter().filter(|p| p.home == Some(team)).count() != 1 {
            return Err(format!("{} needs exactly one home point", team.name()));
        }
    }
    // (`SupplyState` has a bit for each.)
    if map.supplies.len() > crate::supply::MAX_SUPPLIES {
        return Err(format!("the map can have at most {} supplies", crate::supply::MAX_SUPPLIES));
    }
    Ok(map)
}

/// The game's own map file (what the editor opens by default).
pub const DEFAULT_MAP_JSON: &str = MAP_JSON;

/// Half the width of the playable area.
pub fn arena_half() -> f32 {
    map().half_size
}

/// The middle of the flat, empty test range, on the ground.
pub fn test_range() -> Vec3 {
    let c = map().test_range;
    Vec3::new(c.x, crate::terrain::height(c.x, c.z), c.z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_kinds_are_checked_when_a_map_is_read() {
        for kind in StructureKind::ALL {
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("{:?}", kind.name()));
        }
        assert!(MAP_JSON.contains(r#""kind": "house""#) || MAP_JSON.contains(r#""kind":"house""#));
        let typo = MAP_JSON.replacen(r#""house""#, r#""hosue""#, 1);
        assert!(parse(&typo).unwrap_err().contains("hosue"));
    }
}

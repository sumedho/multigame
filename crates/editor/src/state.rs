//! The map being edited, what's selected, undo history, and loading / saving.

use bevy::prelude::*;
use shared::conquest::{POINT_COUNT, PointDef};
use shared::level::Block;
use shared::map::MapDef;
use shared::terrain::Grid;
use std::path::PathBuf;

#[derive(Resource)]
pub struct Editor {
    pub map: MapDef,
    pub path: PathBuf,
    pub dirty: bool,
    pub selection: Option<Selection>,
    /// Bumped whenever the map changes, so the scene knows to rebuild.
    pub revision: u64,
    pub status: String,
    undo: Vec<MapDef>,
    redo: Vec<MapDef>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Selection {
    Point(usize),
    Vehicle(usize),
    Structure(usize),
    /// An ammo crate, health pack or vehicle pad.
    Supply(usize),
    Feature(usize),
    /// One corner of a ridge, trench or road path.
    FeatureVertex(usize, usize),
}

impl Editor {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let json = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let map = shared::map::parse(&json)?;
        Ok(Self {
            status: format!("Opened {}", path.display()),
            map,
            path,
            dirty: false,
            selection: None,
            revision: 1,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    pub fn save(&mut self) {
        let result = shared::map::parse(&format_map(&self.map))
            .and_then(|_| std::fs::write(&self.path, format_map(&self.map)).map_err(|e| e.to_string()));
        self.status = match result {
            Ok(()) => {
                self.dirty = false;
                format!("Saved {}", self.path.display())
            }
            Err(e) => format!("Not saved: {e}"),
        };
    }

    /// Call before changing the map, so the change can be undone.
    pub fn checkpoint(&mut self) {
        self.undo.push(self.map.clone());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Call after changing the map.
    pub fn changed(&mut self) {
        self.dirty = true;
        self.revision += 1;
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.map, prev));
            self.fix_selection();
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.map, next));
            self.fix_selection();
            self.changed();
        }
    }

    /// Drop the selection if it no longer exists.
    pub fn fix_selection(&mut self) {
        let m = &self.map;
        let ok = match self.selection {
            Some(Selection::Point(i)) => i < m.points.len(),
            Some(Selection::Vehicle(i)) => i < m.vehicles.len(),
            Some(Selection::Structure(i)) => i < m.structures.len(),
            Some(Selection::Supply(i)) => i < m.supplies.len(),
            Some(Selection::Feature(i)) => i < m.features.len(),
            Some(Selection::FeatureVertex(i, v)) => {
                m.features.get(i).and_then(feature_path).is_some_and(|p| v < p.len())
            }
            None => true,
        };
        if !ok {
            self.selection = None;
        }
    }

    pub fn delete_selection(&mut self) {
        let Some(sel) = self.selection else {
            return;
        };
        self.checkpoint();
        match sel {
            Selection::Point(_) => {
                self.status = "Control points can't be deleted (the game needs exactly five)".into();
                return;
            }
            Selection::Vehicle(i) => {
                self.map.vehicles.remove(i);
            }
            Selection::Structure(i) => {
                self.map.structures.remove(i);
            }
            Selection::Supply(i) => {
                self.map.supplies.remove(i);
            }
            Selection::Feature(i) => {
                self.map.features.remove(i);
            }
            Selection::FeatureVertex(i, v) => {
                if let Some(path) = self.map.features.get_mut(i).and_then(feature_path_mut) {
                    if path.len() > 2 {
                        path.remove(v);
                    } else {
                        self.status = "A path needs at least two points".into();
                        return;
                    }
                }
            }
        }
        self.selection = None;
        self.changed();
    }
}

pub fn feature_path(f: &shared::map::Feature) -> Option<&Vec<[f32; 2]>> {
    use shared::map::Feature::*;
    match f {
        Ridge { points, .. } | Trench { points, .. } | Road { points, .. } | River { points, .. } | Land { points, .. } => Some(points),
        Plateau { .. } | Lake { .. } => None,
    }
}

pub fn feature_path_mut(f: &mut shared::map::Feature) -> Option<&mut Vec<[f32; 2]>> {
    use shared::map::Feature::*;
    match f {
        Ridge { points, .. } | Trench { points, .. } | Road { points, .. } | River { points, .. } | Land { points, .. } => Some(points),
        Plateau { .. } | Lake { .. } => None,
    }
}

/// What the map builds into: terrain, blocks and points, exactly as the game builds them.
#[derive(Resource)]
pub struct Built {
    pub grid: Grid,
    pub blocks: Vec<Block>,
    pub points: [PointDef; POINT_COUNT],
    pub revision: u64,
}

impl Built {
    pub fn new(map: &MapDef, revision: u64) -> Self {
        let grid = Grid::build(map);
        let blocks = shared::level::build_blocks(map, &grid);
        let points = shared::conquest::points_in(map, &grid);
        Self { grid, blocks, points, revision }
    }
}

/// The map as JSON in the house style: one line per top-level setting, and one line per entry in
/// the lists (points, vehicles, structures...), so diffs stay readable.
pub fn format_map(m: &MapDef) -> String {
    let value = serde_json::to_value(m).expect("maps always serialise");
    let obj = value.as_object().expect("a map is an object");
    let mut out = String::from("{\n");
    for (i, (key, val)) in obj.iter().enumerate() {
        let comma = if i + 1 < obj.len() { "," } else { "" };
        match val {
            serde_json::Value::Array(items) if !items.is_empty() => {
                out += &format!("  {}: [\n", serde_json::to_string(key).unwrap());
                let lines: Vec<String> = items.iter().map(|it| format!("    {}", serde_json::to_string(it).unwrap())).collect();
                out += &lines.join(",\n");
                out += &format!("\n  ]{comma}\n");
            }
            _ => out += &format!("  {}: {}{comma}\n", serde_json::to_string(key).unwrap(), serde_json::to_string(val).unwrap()),
        }
    }
    out += "}\n";
    out
}

/// Problems worth knowing about before playtesting.
pub fn warnings(map: &MapDef, built: &Built) -> Vec<String> {
    let mut out = Vec::new();
    let inner = map.half_size - map.terrain.edge_width;
    for (kind, pos, _) in shared::vehicle::vehicle_spawns_in(map, &built.grid) {
        let aabb = shared::level::Aabb::new(pos, kind.half());
        if built.blocks.iter().any(|b| b.aabb().intersects(&aabb)) {
            out.push(format!("A {} spawns inside a block at ({:.0}, {:.0})", kind.spec().name, pos.x, pos.z));
        }
        if pos.x.abs() > inner || pos.z.abs() > inner {
            out.push(format!("A {} spawns on the edge slope at ({:.0}, {:.0})", kind.spec().name, pos.x, pos.z));
        }
    }
    if map.supplies.len() > 64 {
        out.push(format!("{} supplies: only the first 64 health packs can be tracked", map.supplies.len()));
    }
    for s in shared::supply::supplies_in(map, &built.grid, &built.blocks) {
        let probe = s.pos + Vec3::Y * 0.4;
        if built.blocks.iter().any(|b| {
            let a = b.aabb();
            probe.cmpgt(a.min).all() && probe.cmplt(a.max).all()
        }) {
            out.push(format!("A {} is inside a block at ({:.0}, {:.0})", s.kind.name(), s.pos.x, s.pos.z));
        }
    }
    for p in &built.points {
        if p.pos.x.abs() > inner || p.pos.z.abs() > inner {
            out.push(format!("Point {} is on the edge slope", p.name));
        }
    }
    for (i, a) in built.points.iter().enumerate() {
        for b in &built.points[i + 1..] {
            if a.pos.distance(b.pos) < a.radius + b.radius + 20.0 {
                out.push(format!("Points {} and {} are very close", a.name, b.name));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_round_trips() {
        let map = shared::map::parse(shared::map::DEFAULT_MAP_JSON).unwrap();
        let json = format_map(&map);
        let again = shared::map::parse(&json).unwrap();
        assert_eq!(format_map(&again), json);
        assert_eq!(again.points.len(), map.points.len());
    }
}

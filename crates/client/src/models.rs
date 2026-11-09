//! The 3D models: vehicles, guns and the soldier, made by the Blender scripts in `art/` (see
//! `scripts/build-art.sh` and `art/README.md`). The `.glb` files live in `src/models/` and are
//! embedded in the binary, so native, browser and test runs all find them without asset paths.
//!
//! Models use a few named materials; "Team" and "TeamGlow" are recoloured here to a team colour
//! (see [`TeamTint`]).

use bevy::asset::embedded_asset;
use bevy::gltf::{Gltf, GltfAssetLabel, GltfMaterialName};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::world_serialization::{WorldAsset, WorldAssetRoot, WorldInstanceReady};
use shared::vehicle::Vehicle;
use shared::weapon::WeaponKind;

pub struct ModelsPlugin;

impl Plugin for ModelsPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "models/buggy.glb");
        embedded_asset!(app, "models/tank.glb");
        embedded_asset!(app, "models/gunship.glb");
        embedded_asset!(app, "models/wasp.glb");
        embedded_asset!(app, "models/rifle.glb");
        embedded_asset!(app, "models/carbine.glb");
        embedded_asset!(app, "models/marksman.glb");
        embedded_asset!(app, "models/launcher.glb");
        embedded_asset!(app, "models/smg.glb");
        embedded_asset!(app, "models/grenade_launcher.glb");
        embedded_asset!(app, "models/soldier.glb");
        app.init_resource::<TintMaterials>()
            .add_systems(PreStartup, load_models)
            .add_observer(on_model_ready)
            .add_systems(Update, retint);
    }
}

#[derive(Resource)]
pub struct Models {
    buggy: Handle<WorldAsset>,
    tank: Handle<WorldAsset>,
    gunship: Handle<WorldAsset>,
    wasp: Handle<WorldAsset>,
    rifle: Handle<WorldAsset>,
    carbine: Handle<WorldAsset>,
    marksman: Handle<WorldAsset>,
    launcher: Handle<WorldAsset>,
    smg: Handle<WorldAsset>,
    grenade_launcher: Handle<WorldAsset>,
    pub soldier: Handle<WorldAsset>,
    /// The soldier's file as a whole, for its animations.
    pub soldier_gltf: Handle<Gltf>,
}

impl Models {
    pub fn vehicle(&self, kind: Vehicle) -> WorldAssetRoot {
        WorldAssetRoot(
            match kind {
                Vehicle::Buggy => &self.buggy,
                Vehicle::Tank => &self.tank,
                Vehicle::Gunship => &self.gunship,
                Vehicle::Bike => &self.wasp,
            }
            .clone(),
        )
    }

    pub fn weapon(&self, kind: WeaponKind) -> WorldAssetRoot {
        WorldAssetRoot(
            match kind {
                WeaponKind::Rifle => &self.rifle,
                WeaponKind::Carbine => &self.carbine,
                WeaponKind::Marksman => &self.marksman,
                WeaponKind::Launcher => &self.launcher,
                WeaponKind::Smg => &self.smg,
                WeaponKind::GrenadeLauncher => &self.grenade_launcher,
            }
            .clone(),
        )
    }
}

/// Where a gun's barrel ends, relative to its grip (matches the "Muzzle" nodes in art/weapons.py).
pub fn muzzle(kind: WeaponKind) -> Vec3 {
    match kind {
        WeaponKind::Rifle => Vec3::new(0.0, 0.01, -0.56),
        WeaponKind::Carbine => Vec3::new(0.0, 0.0, -0.44),
        WeaponKind::Marksman => Vec3::new(0.0, 0.01, -0.84),
        WeaponKind::Launcher => Vec3::new(0.0, 0.06, -0.645),
        WeaponKind::Smg => Vec3::new(0.0, 0.0, -0.36),
        WeaponKind::GrenadeLauncher => Vec3::new(0.0, -0.07, -0.513),
    }
}

/// Where your eye goes when aiming down this gun's sights, relative to its grip: just behind the
/// sight, on its sight line (matches the sights in art/weapons.py).
pub fn sight_eye(kind: WeaponKind) -> Vec3 {
    match kind {
        WeaponKind::Rifle => Vec3::new(0.0, 0.09, 0.24),
        WeaponKind::Carbine => Vec3::new(0.0, 0.085, 0.22),
        WeaponKind::Marksman => Vec3::new(0.0, 0.105, 0.17),
        WeaponKind::Launcher => Vec3::new(0.0, 0.175, 0.12),
        WeaponKind::Smg => Vec3::new(0.0, 0.08, 0.2),
        WeaponKind::GrenadeLauncher => Vec3::new(0.0, 0.13, 0.3),
    }
}

/// Field of view (degrees) when fully aimed: a slight zoom, or a real one through a scope.
pub fn aim_fov(kind: WeaponKind) -> f32 {
    match kind {
        // About 2x: enough to pick people out at range, well short of the marksman's scope.
        WeaponKind::Rifle => 45.0,
        WeaponKind::Carbine => 60.0,
        WeaponKind::Marksman => 25.0,
        WeaponKind::Launcher => 40.0,
        WeaponKind::Smg => 64.0,
        // A slight zoom, keeping the 100 m mark on the sight's ladder in view.
        WeaponKind::GrenadeLauncher => 58.0,
    }
}

/// Guns with a magnifying scope show a scope view (rather than the gun) when fully aimed: the
/// marksman rifle, and the launcher's guidance optic.
pub fn has_scope(kind: WeaponKind) -> bool {
    matches!(kind, WeaponKind::Marksman | WeaponKind::Launcher)
}

fn path(name: &str) -> String {
    format!("embedded://client/models/{name}.glb")
}

fn load_models(assets: Res<AssetServer>, mut commands: Commands) {
    let scene = |name: &str| assets.load(GltfAssetLabel::Scene(0).from_asset(path(name)));
    commands.insert_resource(Models {
        buggy: scene("buggy"),
        tank: scene("tank"),
        gunship: scene("gunship"),
        wasp: scene("wasp"),
        rifle: scene("rifle"),
        carbine: scene("carbine"),
        marksman: scene("marksman"),
        launcher: scene("launcher"),
        smg: scene("smg"),
        grenade_launcher: scene("grenade_launcher"),
        soldier: scene("soldier"),
        soldier_gltf: assets.load(path("soldier")),
    });
}

// ---------------------------------------------------------------------------------------------
// Team colours
// ---------------------------------------------------------------------------------------------

/// On a model's root: recolour its "Team" / "TeamGlow" parts to this colour.
#[derive(Component, Clone, Copy, PartialEq)]
pub struct TeamTint(pub Color);

/// A recolourable part, and the model root whose [`TeamTint`] it follows.
#[derive(Component)]
struct TeamPaint {
    root: Entity,
    glow: bool,
}

#[derive(Resource, Default)]
struct TintMaterials(HashMap<([u8; 4], bool), Handle<StandardMaterial>>);

impl TintMaterials {
    fn get(&mut self, color: Color, glow: bool, materials: &mut Assets<StandardMaterial>) -> Handle<StandardMaterial> {
        let key = (color.to_srgba().to_u8_array(), glow);
        self.0
            .entry(key)
            .or_insert_with(|| {
                materials.add(if glow {
                    StandardMaterial { base_color: color, emissive: LinearRgba::from(color) * 4.0, ..default() }
                } else {
                    StandardMaterial { base_color: color, perceptual_roughness: 0.6, metallic: 0.1, ..default() }
                })
            })
            .clone()
    }
}

/// A model has spawned: find its recolourable parts.
fn on_model_ready(
    ready: On<WorldInstanceReady>,
    tints: Query<&TeamTint>,
    children: Query<&Children>,
    names: Query<&GltfMaterialName>,
    mut cache: ResMut<TintMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let root = ready.entity;
    let Ok(tint) = tints.get(root) else {
        return;
    };
    for e in children.iter_descendants(root) {
        let Ok(name) = names.get(e) else {
            continue;
        };
        let glow = match name.0.as_str() {
            "Team" => false,
            "TeamGlow" => true,
            _ => continue,
        };
        commands
            .entity(e)
            .insert((TeamPaint { root, glow }, MeshMaterial3d(cache.get(tint.0, glow, &mut materials))));
    }
}

/// Follow team changes.
fn retint(
    changed: Query<(Entity, &TeamTint), Changed<TeamTint>>,
    mut parts: Query<(&TeamPaint, &mut MeshMaterial3d<StandardMaterial>)>,
    mut cache: ResMut<TintMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (root, tint) in &changed {
        for (paint, mut material) in &mut parts {
            if paint.root == root {
                material.0 = cache.get(tint.0, paint.glow, &mut materials);
            }
        }
    }
}

/// Find a named node among an entity's descendants.
pub fn find_named(root: Entity, name: &str, children: &Query<&Children>, names: &Query<&Name>) -> Option<Entity> {
    children.iter_descendants(root).find(|e| names.get(*e).is_ok_and(|n| n.as_str() == name))
}

#[cfg(test)]
mod tests {
    //! The models come from the Blender scripts in art/; check they still have what the game
    //! looks up by name, so the two can't drift apart unnoticed.
    use super::*;

    /// The JSON chunk of a .glb file.
    fn gltf_json(glb: &[u8]) -> serde_json::Value {
        assert_eq!(&glb[0..4], b"glTF");
        let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&glb[20..20 + len]).unwrap()
    }

    fn node_names(json: &serde_json::Value) -> Vec<String> {
        json["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str().map(String::from)).collect()
    }

    #[test]
    fn soldier_has_its_bones_and_animations() {
        let json = gltf_json(include_bytes!("models/soldier.glb"));
        let nodes = node_names(&json);
        for bone in ["hips", "spine", "chest", "head", "WeaponSocket"] {
            assert!(nodes.iter().any(|n| n == bone), "soldier.glb has no '{bone}' node");
        }
        let anims: Vec<_> = json["animations"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
        for anim in ["idle", "run", "sprint", "jump", "sit", "death"] {
            assert!(anims.contains(&anim), "soldier.glb has no '{anim}' animation (has {anims:?})");
        }
    }

    #[test]
    fn armed_vehicles_have_turrets() {
        for glb in [&include_bytes!("models/tank.glb")[..], &include_bytes!("models/gunship.glb")[..]] {
            let nodes = node_names(&gltf_json(glb));
            assert!(nodes.iter().any(|n| n == "Turret") && nodes.iter().any(|n| n == "Barrel"), "{nodes:?}");
        }
    }

    #[test]
    fn muzzles_match_the_models() {
        for (kind, glb) in [
            (WeaponKind::Rifle, &include_bytes!("models/rifle.glb")[..]),
            (WeaponKind::Carbine, &include_bytes!("models/carbine.glb")[..]),
            (WeaponKind::Marksman, &include_bytes!("models/marksman.glb")[..]),
            (WeaponKind::Launcher, &include_bytes!("models/launcher.glb")[..]),
            (WeaponKind::Smg, &include_bytes!("models/smg.glb")[..]),
        ] {
            let json = gltf_json(glb);
            let node = json["nodes"].as_array().unwrap().iter().find(|n| n["name"] == "Muzzle").expect("no Muzzle node");
            let t: Vec<f32> = node["translation"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            let at = Vec3::new(t[0], t[1], t[2]);
            assert!(at.distance(muzzle(kind)) < 0.01, "{kind:?}: model's muzzle is at {at}, code says {}", muzzle(kind));
        }
    }
}

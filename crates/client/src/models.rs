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
use shared::classes::Class;
use shared::vehicle::Vehicle;
use shared::weapon::WeaponKind;

use crate::model_material::{Detail, ModelMaterial, model_material};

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
        embedded_asset!(app, "models/hands_rifle.glb");
        embedded_asset!(app, "models/hands_carbine.glb");
        embedded_asset!(app, "models/hands_marksman.glb");
        embedded_asset!(app, "models/hands_launcher.glb");
        embedded_asset!(app, "models/hands_smg.glb");
        embedded_asset!(app, "models/hands_grenade_launcher.glb");
        embedded_asset!(app, "models/soldier_assault.glb");
        embedded_asset!(app, "models/soldier_engineer.glb");
        embedded_asset!(app, "models/soldier_medic.glb");
        embedded_asset!(app, "models/soldier_recon.glb");
        embedded_asset!(app, "models/grenade.glb");
        embedded_asset!(app, "models/charge.glb");
        embedded_asset!(app, "models/rocket.glb");
        embedded_asset!(app, "models/pouch.glb");
        embedded_asset!(app, "models/ammo_crate.glb");
        embedded_asset!(app, "models/medkit.glb");
        embedded_asset!(app, "models/pad.glb");
        embedded_asset!(app, "models/flag.glb");
        embedded_asset!(app, "models/banner.glb");
        app.init_resource::<TintMaterials>()
            .init_resource::<DetailMaterials>()
            .add_systems(PreStartup, load_models)
            .add_observer(on_model_ready)
            .add_systems(Update, retint);
    }
}

/// The small things (made by art/props.py, which says where each one's origin is).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Grenade,
    Charge,
    Rocket,
    Pouch,
    AmmoCrate,
    Medkit,
    Pad,
    Flag,
    Banner,
}

impl Prop {
    const ALL: [(Prop, &str); 9] = [
        (Prop::Grenade, "grenade"),
        (Prop::Charge, "charge"),
        (Prop::Rocket, "rocket"),
        (Prop::Pouch, "pouch"),
        (Prop::AmmoCrate, "ammo_crate"),
        (Prop::Medkit, "medkit"),
        (Prop::Pad, "pad"),
        (Prop::Flag, "flag"),
        (Prop::Banner, "banner"),
    ];
}

/// The light lines of something no team has: hardly lit.
pub const UNLIT: Color = Color::srgb(0.22, 0.25, 0.27);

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
    /// In the order of [`Prop::ALL`].
    props: [Handle<WorldAsset>; 9],
    /// In the order of [`GUNS`].
    hands: [Handle<WorldAsset>; 6],
    /// In the order of [`Class::ALL`].
    soldiers: [Handle<WorldAsset>; 4],
    /// The assault soldier's file as a whole, for the animations (every class plays them: they
    /// share a skeleton).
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

impl Models {
    pub fn soldier(&self, class: Class) -> WorldAssetRoot {
        WorldAssetRoot(self.soldiers[class_index(class)].clone())
    }

    pub fn prop(&self, prop: Prop) -> WorldAssetRoot {
        let i = Prop::ALL.iter().position(|(p, _)| *p == prop).unwrap_or(0);
        WorldAssetRoot(self.props[i].clone())
    }

    /// Your own hands holding this gun, for first person (in the gun's own frame).
    pub fn hands(&self, kind: WeaponKind) -> WorldAssetRoot {
        let i = GUNS.iter().position(|(gun, _)| *gun == kind).unwrap_or(0);
        WorldAssetRoot(self.hands[i].clone())
    }

    /// How a model's surfaces are detailed (see `model_material.rs`).
    fn detail(&self, asset: &Handle<WorldAsset>) -> Detail {
        if self.soldiers.contains(asset) || self.hands.contains(asset) || self.props.contains(asset) {
            Detail::SOLDIER
        } else if [&self.buggy, &self.tank, &self.gunship, &self.wasp].contains(&asset) {
            Detail::VEHICLE
        } else {
            Detail::GUN
        }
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

/// Every gun, with its model's name.
const GUNS: [(WeaponKind, &str); 6] = [
    (WeaponKind::Rifle, "rifle"),
    (WeaponKind::Carbine, "carbine"),
    (WeaponKind::Marksman, "marksman"),
    (WeaponKind::Launcher, "launcher"),
    (WeaponKind::Smg, "smg"),
    (WeaponKind::GrenadeLauncher, "grenade_launcher"),
];

fn class_index(class: Class) -> usize {
    Class::ALL.iter().position(|c| *c == class).unwrap_or(0)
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
        props: Prop::ALL.map(|(_, name)| scene(name)),
        hands: GUNS.map(|(_, name)| scene(&format!("hands_{name}"))),
        soldiers: Class::ALL.map(|c| scene(&format!("soldier_{}", c.name().to_lowercase()))),
        soldier_gltf: assets.load(path("soldier_assault")),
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
struct TintMaterials(HashMap<([u8; 4], bool), Handle<ModelMaterial>>);

impl TintMaterials {
    fn get(&mut self, color: Color, glow: bool, materials: &mut Assets<ModelMaterial>) -> Handle<ModelMaterial> {
        let key = (color.to_srgba().to_u8_array(), glow);
        self.0
            .entry(key)
            .or_insert_with(|| {
                materials.add(if glow {
                    model_material(StandardMaterial { base_color: color, emissive: LinearRgba::from(color) * 4.0, ..default() }, Detail::GLOW)
                } else {
                    model_material(StandardMaterial { base_color: color, perceptual_roughness: 0.6, metallic: 0.1, ..default() }, Detail::PAINT)
                })
            })
            .clone()
    }
}

/// A part of a vehicle's hull, which gets stripes in the colour of the [`TeamTint`] on `root`.
#[derive(Component)]
struct Livery {
    root: Entity,
    source: Handle<StandardMaterial>,
}

/// The models' own materials, redone as [`ModelMaterial`]s (by source material, detail and any
/// team stripes).
#[derive(Resource, Default)]
struct DetailMaterials(HashMap<(AssetId<StandardMaterial>, [u32; 3], Option<[u8; 4]>), Handle<ModelMaterial>>);

impl DetailMaterials {
    fn get(&mut self, source: &Handle<StandardMaterial>, base: &StandardMaterial, detail: Detail, tint: Option<Color>, materials: &mut Assets<ModelMaterial>) -> Handle<ModelMaterial> {
        // (No crew, no stripes.)
        let tint = tint.filter(|c| *c != UNLIT);
        let key = (source.id(), detail.key(), tint.map(|c| c.to_srgba().to_u8_array()));
        self.0.entry(key).or_insert_with(|| materials.add(crate::model_material::painted(base.clone(), detail, tint))).clone()
    }
}

/// A model has spawned: give its parts the detailed model material (see `model_material.rs`),
/// and find its recolourable parts.
#[allow(clippy::too_many_arguments)]
fn on_model_ready(
    ready: On<WorldInstanceReady>,
    roots: Query<(Option<&TeamTint>, Option<&WorldAssetRoot>)>,
    children: Query<&Children>,
    parts: Query<(&MeshMaterial3d<StandardMaterial>, Option<&GltfMaterialName>)>,
    models: Option<Res<Models>>,
    mut tint_cache: ResMut<TintMaterials>,
    mut detail_cache: ResMut<DetailMaterials>,
    standard: Res<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<ModelMaterial>>,
    mut commands: Commands,
) {
    let root = ready.entity;
    let Ok((tint, asset)) = roots.get(root) else {
        return;
    };
    let detail = match (&models, asset) {
        (Some(models), Some(asset)) => models.detail(&asset.0),
        _ => Detail::VEHICLE,
    };
    for e in children.iter_descendants(root) {
        let Ok((MeshMaterial3d(source), name)) = parts.get(e) else {
            continue;
        };
        let glow = match name.map(|n| n.0.as_str()) {
            Some("Team") => Some(false),
            Some("TeamGlow") => Some(true),
            _ => None,
        };
        if let (Some(glow), Some(tint)) = (glow, tint) {
            commands
                .entity(e)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert((TeamPaint { root, glow }, MeshMaterial3d(tint_cache.get(tint.0, glow, &mut materials))));
            continue;
        }
        let Some(base) = standard.get(source) else {
            continue;
        };
        // Glowing and see-through parts stay as they are.
        if base.emissive != LinearRgba::BLACK || base.alpha_mode != AlphaMode::Opaque {
            continue;
        }
        let vehicle = detail == Detail::VEHICLE && tint.is_some();
        let handle = detail_cache.get(source, base, detail, tint.filter(|_| vehicle).map(|t| t.0), &mut materials);
        if vehicle {
            commands.entity(e).insert(Livery { root, source: source.clone() });
        }
        commands.entity(e).remove::<MeshMaterial3d<StandardMaterial>>().insert(MeshMaterial3d(handle));
    }
}

/// Follow team changes.
fn retint(
    changed: Query<(Entity, &TeamTint), Changed<TeamTint>>,
    mut parts: Query<(&TeamPaint, &mut MeshMaterial3d<ModelMaterial>), Without<Livery>>,
    mut hulls: Query<(&Livery, &mut MeshMaterial3d<ModelMaterial>), Without<TeamPaint>>,
    standard: Res<Assets<StandardMaterial>>,
    mut details: ResMut<DetailMaterials>,
    mut cache: ResMut<TintMaterials>,
    mut materials: ResMut<Assets<ModelMaterial>>,
) {
    for (root, tint) in &changed {
        for (paint, mut material) in &mut parts {
            if paint.root == root {
                material.0 = cache.get(tint.0, paint.glow, &mut materials);
            }
        }
        for (hull, mut material) in &mut hulls {
            if hull.root == root && let Some(base) = standard.get(&hull.source) {
                material.0 = details.get(&hull.source, base, Detail::VEHICLE, Some(tint.0), &mut materials);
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
        for (class, glb) in [
            ("assault", &include_bytes!("models/soldier_assault.glb")[..]),
            ("engineer", &include_bytes!("models/soldier_engineer.glb")[..]),
            ("medic", &include_bytes!("models/soldier_medic.glb")[..]),
            ("recon", &include_bytes!("models/soldier_recon.glb")[..]),
        ] {
            let json = gltf_json(glb);
            let nodes = node_names(&json);
            for bone in ["hips", "spine", "chest", "head", "WeaponSocket"] {
                assert!(nodes.iter().any(|n| n == bone), "the {class} has no '{bone}' node");
            }
            // The assault's file has the animations everyone plays; the others need one of their
            // own, or their bones wouldn't be set up to be animated.
            let anims: Vec<_> = json["animations"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
            let needed: &[&str] = match class {
                "assault" => &["idle", "run", "sprint", "jump", "sit", "ride", "drive", "pilot", "gunner", "death", "facedown"],
                _ => &["idle"],
            };
            for anim in needed {
                assert!(anims.contains(anim), "the {class} has no '{anim}' animation (has {anims:?})");
            }
        }
    }

    #[test]
    fn armed_vehicles_have_turrets() {
        for glb in [&include_bytes!("models/tank.glb")[..], &include_bytes!("models/gunship.glb")[..]] {
            let nodes = node_names(&gltf_json(glb));
            assert!(nodes.iter().any(|n| n == "Turret") && nodes.iter().any(|n| n == "Barrel"), "{nodes:?}");
        }
        // The gunship's engines tilt, and it has a missile to show for each one it carries.
        let nodes = node_names(&gltf_json(&include_bytes!("models/gunship.glb")[..]));
        let missiles = (0..shared::vehicle::MISSILE_RACK).map(|i| format!("Missile{i}"));
        for part in ["EngineL".to_string(), "EngineR".to_string()].into_iter().chain(missiles) {
            assert!(nodes.contains(&part), "the gunship has no '{part}' node (has {nodes:?})");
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

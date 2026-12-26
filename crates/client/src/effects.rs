//! Things that tie what moves to the ground and light up the scene, all cosmetic and cheap (flat
//! quads, a few short-lived lights, no new models):
//!
//! - **Contact blobs**: a soft dark patch on the ground under every vehicle and soldier (Bevy's
//!   forward decals, so it fades into the ground instead of floating), fading as a vehicle rises.
//! - **Hover glow**: a patch of the crew's team colour on the ground under the hover vehicles.
//! - **Dust**: puffs kicked up by hover vehicles moving fast near the ground and by aircraft
//!   hovering low, coloured like the ground underneath.
//! - **Scorch marks** where explosions hit the ground, fading away after a while.
//! - **Flashes**: short-lived point lights for explosions, heavy guns and your own muzzle.

use bevy::light::NotShadowCaster;
use bevy::pbr::decal::{ForwardDecal, ForwardDecalMaterial, ForwardDecalMaterialExt};
use bevy::pbr::ExtendedMaterial;
use bevy::prelude::*;
use shared::protocol::{Health, PlayerId, Position};
use shared::vehicle::{Seated, Vehicle};

use crate::player::LocalPlayer;

pub struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_assets)
            .add_systems(Update, (place_vehicle_blobs, place_soldier_blobs, kick_dust, fade_dust, fade_scorches, fade_flashes, fade_shapes));
    }
}

pub type DecalMaterial = ForwardDecalMaterial<StandardMaterial>;

#[derive(Resource)]
pub struct EffectAssets {
    blob: Handle<DecalMaterial>,
    soot: Handle<DecalMaterial>,
    glow_texture: Handle<Image>,
    blob_texture: Handle<Image>,
    dust: Handle<Mesh>,
    dust_material: Handle<StandardMaterial>,
}

/// A soft round spot texture: `alpha(r)` from the centre (r = 0) to the edge (r = 1).
fn spot(images: &mut Assets<Image>, alpha: impl Fn(f32) -> f32) -> Handle<Image> {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    const N: usize = 64;
    let mut data = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            // A little roughness on the edge, so scorches aren't perfect circles.
            let wobble = 1.0 + 0.08 * (d.y.atan2(d.x) * 5.0).sin() * d.length();
            let a = alpha((d.length() * wobble).min(1.0)).clamp(0.0, 1.0);
            data.extend_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
        }
    }
    let mut image = Image::new(
        Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = bevy::image::ImageSampler::linear();
    images.add(image)
}

/// A decal material. `fade` (m): how far off the decal's plane a surface can be and still take
/// it (the terrain's facets bend away from a flat quad).
fn decal(base: StandardMaterial, fade: f32) -> DecalMaterial {
    ExtendedMaterial { base, extension: ForwardDecalMaterialExt { depth_fade_factor: fade } }
}

fn init_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut decals: ResMut<Assets<DecalMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let blob_texture = spot(&mut images, |r| (1.0 - r * r).powi(2) * 0.85);
    let glow_texture = spot(&mut images, |r| (1.0 - r).powi(2));
    // Burnt in the middle, a ragged sooty ring round it.
    let soot_texture = spot(&mut images, |r| if r < 0.5 { 0.92 } else { 0.92 * (1.0 - (r - 0.5) / 0.5).powf(1.5) });
    let blob = decals.add(decal(StandardMaterial {
        base_color: Color::srgba(0.0, 0.0, 0.0, 0.75),
        base_color_texture: Some(blob_texture.clone()),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    }, 1.5));
    let soot = decals.add(decal(StandardMaterial {
        base_color: Color::srgba(0.04, 0.035, 0.03, 1.0),
        base_color_texture: Some(soot_texture),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    }, 3.0));
    commands.insert_resource(FadeAssets {
        ring: meshes.add(ring_mesh()),
        shell: meshes.add(shell_mesh()),
        blast: fade_levels(&mut materials, LinearRgba::rgb(2.6, 1.5, 0.8)),
        shield: [shared::conquest::Team::Cobalt, shared::conquest::Team::Ember].map(|t| fade_levels(&mut materials, LinearRgba::from(t.color()) * 2.2)),
    });
    commands.insert_resource(EffectAssets {
        blob,
        soot,
        glow_texture,
        blob_texture,
        dust: meshes.add(Sphere::new(0.5).mesh().ico(1).unwrap()),
        dust_material: materials.add(StandardMaterial {
            base_color: Color::srgba(0.62, 0.58, 0.48, 0.25),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 1.0,
            ..default()
        }),
    });
}

// ---------------------------------------------------------------------------------------------
// Shockwaves and shield flashes: glowing shapes that grow and fade
// ---------------------------------------------------------------------------------------------

/// How many brightnesses each fading colour comes in (a material each, so they still batch).
const LEVELS: usize = 7;
type Levels = [Handle<StandardMaterial>; LEVELS];

#[derive(Resource)]
pub struct FadeAssets {
    ring: Handle<Mesh>,
    shell: Handle<Mesh>,
    blast: Levels,
    shield: [Levels; 2],
}

fn fade_levels(materials: &mut Assets<StandardMaterial>, c: LinearRgba) -> Levels {
    core::array::from_fn(|i| {
        let k = (1.0 - i as f32 / LEVELS as f32).powf(1.6);
        materials.add(StandardMaterial {
            base_color: Color::LinearRgba(c * k),
            alpha_mode: AlphaMode::Add,
            unlit: true,
            cull_mode: None,
            ..default()
        })
    })
}

/// A flat ring of radius 1, bright at its rim and gone towards the middle.
fn ring_mesh() -> Mesh {
    let mut out = crate::clouds::Facets::default();
    const N: usize = 40;
    let light = |a: f32| LinearRgba::new(1.0, 1.0, 1.0, a);
    for i in 0..N {
        let at = |k: usize, r: f32| {
            let a = k as f32 / N as f32 * core::f32::consts::TAU;
            Vec3::new(a.cos() * r, 0.0, a.sin() * r)
        };
        for (r0, a0, r1, a1) in [(0.62, 0.0, 0.93, 0.8), (0.93, 0.8, 1.0, 0.0)] {
            out.shaded([at(i, r0), at(i + 1, r0), at(i + 1, r1)], [light(a0), light(a0), light(a1)]);
            out.shaded([at(i, r0), at(i + 1, r1), at(i, r1)], [light(a0), light(a1), light(a1)]);
        }
    }
    out.mesh()
}

/// A faceted shell of radius 1, its plates lit unevenly.
fn shell_mesh() -> Mesh {
    let mut out = crate::clouds::Facets::default();
    for (i, t) in crate::clouds::lump(1, 77, -2.0).into_iter().enumerate() {
        out.tri(t.map(|p| p.normalize_or_zero()), LinearRgba::new(1.0, 1.0, 1.0, 0.15 + 0.5 * crate::sky::hash(i as u32)));
    }
    out.mesh()
}

/// One of them, growing from one size to another as it fades.
#[derive(Component)]
struct Fading {
    age: f32,
    secs: f32,
    from: Vec3,
    to: Vec3,
    levels: Levels,
}

fn fading(mesh: &Handle<Mesh>, levels: &Levels, secs: f32, from: Vec3, to: Vec3, at: Transform) -> impl Bundle {
    (
        Fading { age: 0.0, secs, from, to, levels: levels.clone() },
        Mesh3d(mesh.clone()),
        MeshMaterial3d(levels[0].clone()),
        NotShadowCaster,
        at.with_scale(from),
    )
}

/// A blast's shockwave: a ring racing out along the ground (level, if it was up in the air).
pub fn shockwave(commands: &mut Commands, assets: &FadeAssets, at: Vec3, radius: f32) {
    let (ground, normal) = facet(at.x, at.z);
    let low = shared::terrain::water_level(at.x, at.z).is_none() && (at.y - ground).abs() < radius * 0.5;
    let place = if low {
        Transform::from_xyz(at.x, ground + 0.35, at.z).with_rotation(Quat::from_rotation_arc(Vec3::Y, normal))
    } else {
        Transform::from_translation(at)
    };
    commands.spawn(fading(&assets.ring, &assets.blast, 0.4, Vec3::splat(radius * 0.3), Vec3::splat(radius * 1.9), place));
}

/// Someone's been hit: their shield flares round them in their team's colour.
pub fn shield_flash(commands: &mut Commands, assets: &FadeAssets, feet: Vec3, team: shared::conquest::Team, sitting: bool) {
    let (up, size) = if sitting { (1.35, Vec3::new(0.42, 0.55, 0.42)) } else { (0.92, Vec3::new(0.42, 0.98, 0.42)) };
    let place = Transform::from_translation(feet + Vec3::Y * up);
    commands.spawn(fading(&assets.shell, &assets.shield[team.index()], 0.2, size, size * 1.12, place));
}

fn fade_shapes(time: Res<Time>, mut shapes: Query<(Entity, &mut Fading, &mut Transform, &mut MeshMaterial3d<StandardMaterial>)>, mut commands: Commands) {
    for (e, mut f, mut t, mut material) in &mut shapes {
        f.age += time.delta_secs();
        let k = f.age / f.secs;
        if k >= 1.0 {
            commands.entity(e).despawn();
            continue;
        }
        t.scale = f.from.lerp(f.to, 1.0 - (1.0 - k).powi(3));
        let level = &f.levels[(k * LEVELS as f32) as usize];
        if material.0 != *level {
            material.0 = level.clone();
        }
    }
}

/// The drawn terrain's facet under `(x, z)` (the mesh is flat triangles, two per cell, which
/// differ from the smoothly interpolated `terrain::height` by up to tens of centimetres): its
/// height there and its normal.
pub fn facet(x: f32, z: f32) -> (f32, Vec3) {
    let g = shared::terrain::grid();
    let last = (g.n - 2) as f32;
    let fx = ((x - g.origin) / g.cell).clamp(0.0, last + 0.999);
    let fz = ((z - g.origin) / g.cell).clamp(0.0, last + 0.999);
    let (ix, iz) = (fx.floor() as usize, fz.floor() as usize);
    let (tx, tz) = (fx - ix as f32, fz - iz as f32);
    let p = |dx: usize, dz: usize| Vec3::new(dx as f32 * g.cell, g.at(ix + dx, iz + dz), dz as f32 * g.cell);
    let (a, b, c, d) = (p(0, 0), p(1, 0), p(0, 1), p(1, 1));
    // The same split as `world::terrain_mesh`: triangles (a, c, b) and (b, c, d).
    let (u, v, h) = if tx + tz <= 1.0 {
        (b - a, c - a, a.y + (b.y - a.y) * tx + (c.y - a.y) * tz)
    } else {
        (c - d, b - d, d.y + (c.y - d.y) * (1.0 - tx) + (b.y - d.y) * (1.0 - tz))
    };
    let n = v.cross(u).normalize();
    (h, if n.y < 0.0 { -n } else { n })
}

/// Lay a decal flat on the terrain at `(x, z)`: its transform, given the size across.
fn on_ground(x: f32, z: f32, size: f32) -> Transform {
    let (h, normal) = facet(x, z);
    // The decal's quad lies flat (facing +Y): turn it to the ground's normal.
    Transform::from_xyz(x, h, z)
        .with_rotation(Quat::from_rotation_arc(Vec3::Y, normal))
        .with_scale(Vec3::new(size, 1.0, size))
}

// ---------------------------------------------------------------------------------------------
// Contact blobs and hover glow
// ---------------------------------------------------------------------------------------------

/// A vehicle's blob and glow, and how it's moving (for dust).
#[derive(Component)]
struct Grounding {
    blob: Entity,
    blob_material: Handle<DecalMaterial>,
    glow: Option<(Entity, Handle<DecalMaterial>)>,
    last: Option<Vec3>,
    velocity: Vec3,
    dust_in: f32,
}

/// Height above the ground at which a vehicle's blob has faded right out.
const BLOB_FADE: f32 = 9.0;
/// Height above the ground at which the hover glow has gone.
const GLOW_FADE: f32 = 3.5;

fn hovers(kind: Vehicle) -> bool {
    matches!(kind, Vehicle::Tank | Vehicle::Buggy | Vehicle::Bike)
}

#[allow(clippy::type_complexity)]
fn place_vehicle_blobs(
    time: Res<Time>,
    assets: Option<Res<EffectAssets>>,
    mut vehicles: Query<(Entity, &Vehicle, &GlobalTransform, Option<&mut Grounding>)>,
    tints: Query<(&crate::models::TeamTint, &ChildOf)>,
    mut decals: ResMut<Assets<DecalMaterial>>,
    mut transforms: Query<&mut Transform, Without<Vehicle>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let dt = time.delta_secs().max(1e-4);
    for (vehicle, kind, tf, grounding) in &mut vehicles {
        let pos = tf.translation();
        let Some(mut g) = grounding else {
            let template = decals.get(&assets.blob).unwrap().clone();
            let blob_material = decals.add(template);
            let blob = commands
                .spawn((ForwardDecal, MeshMaterial3d(blob_material.clone()), NotShadowCaster, Transform::default()))
                .id();
            let glow = hovers(*kind).then(|| {
                let material = decals.add(decal(StandardMaterial {
                    base_color: Color::NONE,
                    base_color_texture: Some(assets.glow_texture.clone()),
                    alpha_mode: AlphaMode::Add,
                    unlit: true,
                    ..default()
                }, 1.5));
                let e = commands
                    .spawn((ForwardDecal, MeshMaterial3d(material.clone()), NotShadowCaster, Transform::default()))
                    .id();
                (e, material)
            });
            commands.entity(vehicle).insert(Grounding { blob, blob_material, glow, last: None, velocity: Vec3::ZERO, dust_in: 0.0 });
            continue;
        };
        if let Some(last) = g.last {
            let v = (pos - last) / dt;
            // Teleports and respawns aren't motion.
            if v.length() < 200.0 {
                g.velocity = g.velocity.lerp(v, (dt * 8.0).min(1.0));
            }
        }
        g.last = Some(pos);

        let spec = kind.spec();
        let height = pos.y - spec.half.y - shared::terrain::height(pos.x, pos.z);
        let fade = (1.0 - height / BLOB_FADE).clamp(0.0, 1.0);
        let size = 2.6 * spec.half.x.max(spec.half.z) * (1.0 + 0.4 * (1.0 - fade));
        if let Ok(mut t) = transforms.get_mut(g.blob) {
            *t = on_ground(pos.x, pos.z, size);
            t.rotate_local_y(tf.to_scale_rotation_translation().1.to_euler(EulerRot::YXZ).0);
            t.scale.x *= spec.half.x.min(spec.half.z) / spec.half.x.max(spec.half.z) * 0.6 + 0.4;
        }
        set_color(&mut decals, &g.blob_material, Color::srgba(0.0, 0.0, 0.0, 0.75 * fade));
        if let Some((glow, material)) = &g.glow {
            let tint = tints.iter().find(|(_, c)| c.parent() == vehicle).map(|(t, _)| t.0);
            let lit = tint.is_some_and(|c| c != crate::vehicles::UNCREWED);
            let strength = if lit { (1.0 - height / GLOW_FADE).clamp(0.0, 1.0) } else { 0.0 };
            if let Ok(mut t) = transforms.get_mut(*glow) {
                *t = on_ground(pos.x, pos.z, 1.8 * spec.half.x.max(spec.half.z));
            }
            let c = tint.unwrap_or(Color::BLACK).to_linear() * 0.45 * strength;
            set_color(&mut decals, material, Color::LinearRgba(c.with_alpha(strength)));
        }
    }
}

/// Change a decal's colour, only if it's changed enough to see (each change re-uploads it).
fn set_color(decals: &mut Assets<DecalMaterial>, handle: &Handle<DecalMaterial>, color: Color) {
    let close = |a: Color, b: Color| (Vec4::from(a.to_linear().to_f32_array()) - Vec4::from(b.to_linear().to_f32_array())).abs().max_element() < 0.01;
    if decals.get(handle).is_some_and(|m| !close(m.base.base_color, color))
        && let Some(mut m) = decals.get_mut(handle)
    {
        m.base.base_color = color;
    }
}

/// Blobs under soldiers (one each, kept with the player).
#[derive(Component)]
struct SoldierBlob(Entity);

#[allow(clippy::type_complexity)]
fn place_soldier_blobs(
    assets: Option<Res<EffectAssets>>,
    players: Query<
        (Entity, &Position, &Health, Option<&Seated>, Option<&SoldierBlob>),
        (With<PlayerId>, Or<(With<lightyear::prelude::Interpolated>, With<LocalPlayer>)>),
    >,
    mut blobs: Query<(&mut Transform, &mut Visibility), Without<PlayerId>>,
    mut decals: ResMut<Assets<DecalMaterial>>,
    mut shared_material: Local<Option<Handle<DecalMaterial>>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let material = shared_material
        .get_or_insert_with(|| {
            decals.add(decal(StandardMaterial {
                base_color: Color::srgba(0.0, 0.0, 0.0, 0.5),
                base_color_texture: Some(assets.blob_texture.clone()),
                alpha_mode: AlphaMode::Blend,
                unlit: true,
                ..default()
            }, 0.8))
        })
        .clone();
    for (player, pos, health, seated, blob) in &players {
        let Some(SoldierBlob(blob)) = blob else {
            let e = commands
                .spawn((ForwardDecal, MeshMaterial3d(material.clone()), NotShadowCaster, Transform::default()))
                .id();
            commands.entity(player).insert(SoldierBlob(e));
            continue;
        };
        let Ok((mut t, mut vis)) = blobs.get_mut(*blob) else {
            continue;
        };
        let above = pos.0.y - shared::terrain::height(pos.0.x, pos.0.z);
        let show = health.is_alive() && seated.is_none() && above < 1.5;
        *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
        if show {
            *t = on_ground(pos.0.x, pos.0.z, 1.2);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Dust
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct Dust {
    age: f32,
    vel: Vec3,
    size: f32,
}

const DUST_SECS: f32 = 1.4;
/// At most this many puffs about at once.
const MAX_DUST: usize = 160;

fn kick_dust(
    time: Res<Time>,
    assets: Option<Res<EffectAssets>>,
    mut vehicles: Query<(Entity, &Vehicle, &GlobalTransform, &mut Grounding)>,
    crew: Query<&Seated>,
    dust: Query<(), With<Dust>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let dt = time.delta_secs();
    let mut count = dust.iter().count();
    for (vehicle, kind, tf, mut g) in &mut vehicles {
        let pos = tf.translation();
        let spec = kind.spec();
        let ground = shared::terrain::height(pos.x, pos.z);
        // Over water, no dust.
        if shared::terrain::water_level(pos.x, pos.z).is_some() {
            continue;
        }
        let height = pos.y - spec.half.y - ground;
        let speed = g.velocity.length();
        // Puffs per second: hover vehicles by speed, aircraft by how low they are.
        let rate = if *kind == Vehicle::Gunship {
            // Only with its engines running (someone at the controls).
            let flying = crew.iter().any(|s| s.vehicle == vehicle);
            if flying && height < 10.0 { 14.0 * (1.0 - height / 10.0) } else { 0.0 }
        } else if height < 2.5 && speed > 5.0 {
            (speed - 5.0) * 0.9
        } else {
            0.0
        };
        if rate <= 0.0 {
            continue;
        }
        g.dust_in -= dt * rate;
        while g.dust_in < 0.0 && count < MAX_DUST {
            g.dust_in += 1.0;
            count += 1;
            let seed = (pos.x * 12.9898 + pos.z * 78.233 + time.elapsed_secs() * 37.0 + count as f32).sin() * 43758.547;
            let r = |k: f32| ((seed * k).fract() - 0.5) * 2.0;
            let (at, vel, size) = if *kind == Vehicle::Gunship {
                // A ring blown outwards from under the rotor.
                let dir = Vec3::new(r(1.3), 0.0, r(1.7)).normalize_or(Vec3::X);
                (Vec3::new(pos.x, ground + 0.3, pos.z) + dir * 2.5, dir * 9.0 + Vec3::Y * 0.6, 2.2)
            } else {
                // Behind and to the sides, thrown up a little.
                let back = -g.velocity.normalize_or_zero();
                let side = Vec3::new(r(2.1), 0.0, r(2.9)) * spec.half.x;
                (Vec3::new(pos.x, ground + 0.3, pos.z) + back * spec.half.z + side, back * 2.0 + Vec3::Y * 1.2, 1.4 + speed * 0.04)
            };
            commands.spawn((
                Dust { age: 0.0, vel, size },
                Mesh3d(assets.dust.clone()),
                MeshMaterial3d(assets.dust_material.clone()),
                NotShadowCaster,
                Transform::from_translation(at).with_scale(Vec3::splat(size * 0.3)),
            ));
        }
        g.dust_in = g.dust_in.max(-1.0);
    }
}

fn fade_dust(time: Res<Time>, mut puffs: Query<(Entity, &mut Dust, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (e, mut d, mut t) in &mut puffs {
        d.age += dt;
        if d.age >= DUST_SECS {
            commands.entity(e).despawn();
            continue;
        }
        let k = d.age / DUST_SECS;
        d.vel *= 1.0 - (dt * 2.5).min(1.0);
        t.translation += d.vel * dt;
        t.scale = Vec3::splat(d.size * (0.3 + 0.7 * k.sqrt()) * (1.0 - k * k));
    }
}

// ---------------------------------------------------------------------------------------------
// Scorch marks and flashes (called from the explosion and shot effects)
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
pub struct Scorch {
    age: f32,
    size: f32,
}

const SCORCH_SECS: f32 = 45.0;
const SCORCH_FADE_SECS: f32 = 4.0;
const MAX_SCORCHES: usize = 40;

/// An explosion at `at`: leave a scorch mark if it was on (or just over) the ground.
pub fn scorch(commands: &mut Commands, assets: &EffectAssets, at: Vec3, radius: f32, existing: usize) {
    let ground = shared::terrain::height(at.x, at.z);
    if at.y - ground > radius * 0.5 || at.y < ground - 1.0 || existing >= MAX_SCORCHES {
        return;
    }
    if shared::terrain::water_level(at.x, at.z).is_some() {
        return;
    }
    let size = radius * 1.1;
    let mut t = on_ground(at.x, at.z, size);
    // Each one turned differently, so the ragged edges don't line up.
    t.rotate_local_y(at.x * 1.7 + at.z * 2.3);
    commands.spawn((Scorch { age: 0.0, size }, ForwardDecal, MeshMaterial3d(assets.soot.clone()), NotShadowCaster, t));
}

fn fade_scorches(time: Res<Time>, mut marks: Query<(Entity, &mut Scorch, &mut Transform)>, mut commands: Commands) {
    for (e, mut s, mut t) in &mut marks {
        s.age += time.delta_secs();
        if s.age >= SCORCH_SECS {
            commands.entity(e).despawn();
            continue;
        }
        // Shrink away at the end (one shared material, so no fading its colour).
        let k = ((SCORCH_SECS - s.age) / SCORCH_FADE_SECS).min(1.0);
        t.scale = Vec3::new(s.size * k, 1.0, s.size * k);
    }
}

pub type ScorchQuery<'w, 's> = Query<'w, 's, (), With<Scorch>>;

/// A short-lived light.
#[derive(Component)]
pub struct Flash {
    age: f32,
    secs: f32,
    intensity: f32,
}

const MAX_FLASHES: usize = 8;

/// Light up the surroundings for a moment: `intensity` in lumens at its brightest, `range` metres.
pub fn flash(commands: &mut Commands, at: Vec3, color: Color, intensity: f32, range: f32, secs: f32, existing: usize) {
    if existing >= MAX_FLASHES {
        return;
    }
    commands.spawn((
        Flash { age: 0.0, secs, intensity },
        PointLight { color, intensity, range, shadow_maps_enabled: false, ..default() },
        Transform::from_translation(at),
    ));
}

pub type FlashQuery<'w, 's> = Query<'w, 's, (), With<Flash>>;

fn fade_flashes(time: Res<Time>, mut flashes: Query<(Entity, &mut Flash, &mut PointLight)>, mut commands: Commands) {
    for (e, mut f, mut light) in &mut flashes {
        f.age += time.delta_secs();
        if f.age >= f.secs {
            commands.entity(e).despawn();
            continue;
        }
        let k = f.age / f.secs;
        light.intensity = f.intensity * (1.0 - k).powi(2);
    }
}

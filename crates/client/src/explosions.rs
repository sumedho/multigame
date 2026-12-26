//! What an explosion looks like (cosmetic; the server decides what it hurts). Each is a burst of
//! small pieces, sized by its radius:
//!
//! - a white-hot **core** for an instant, with a flash of light;
//! - **fire**: lumps thrown outwards, slowing in the air as they cool from white through orange to
//!   soot, then break up into holes and are gone;
//! - **smoke** rising out of the middle, still glowing at first;
//! - **sparks** arcing away;
//! - on the ground a ring of **dirt** and some clods, on water a crown of **spray**; and a scorch mark.
//!
//! All of it is one material (`puff.wesl`) on a few lumpy meshes. How hot and how far gone each
//! piece is goes to the shader in its `MeshTag`, so hundreds of pieces draw in a few batches. They
//! break up by dropping pixels, not by blending, so they need no sorting.

use bevy::asset::embedded_asset;
use bevy::light::NotShadowCaster;
use bevy::mesh::{MeshTag, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use lightyear::prelude::*;
use shared::protocol::Exploded;

pub struct ExplosionsPlugin;

impl Plugin for ExplosionsPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "puff.wesl");
        app.add_plugins(MaterialPlugin::<PuffMaterial>::default())
            .init_resource::<Blasts>()
            .add_systems(Startup, init_assets)
            .add_systems(Update, (spawn_explosions, burn, fly_puffs).chain());
    }
}

/// Everything that varies is in the `MeshTag`.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct PuffMaterial {}

impl Material for PuffMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/puff.wesl".into()
    }

    // The prepass wouldn't know about the holes.
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

/// Where things have gone off in the last moment, and how long ago (s).
#[derive(Resource, Default)]
pub struct Blasts(pub Vec<(Vec3, f32)>);

/// On fire, for `left` more seconds: flames, and smoke climbing high (taller the bigger it is).
#[derive(Component)]
pub struct Burning {
    pub left: f32,
    pub next: f32,
    pub size: f32,
}

#[derive(Resource)]
pub struct PuffAssets {
    lumps: [Handle<Mesh>; 3],
    material: Handle<PuffMaterial>,
}

fn init_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<PuffMaterial>>) {
    commands.insert_resource(PuffAssets {
        lumps: [1, 2, 3].map(|seed| meshes.add(lump(seed))),
        material: materials.add(PuffMaterial {}),
    });
}

/// A faceted ball with bulges, about 1 m in radius.
fn lump(seed: u32) -> Mesh {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9));
    let bulges: Vec<(Vec3, f32)> = (0..7).map(|_| (rng.direction(), rng.range(0.15, 0.4))).collect();
    let mut mesh = Sphere::new(1.0).mesh().ico(2).expect("a valid icosphere");
    if let Some(VertexAttributeValues::Float32x3(points)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for p in points {
            let d = Vec3::from_array(*p).normalize();
            let out: f32 = bulges.iter().map(|(b, size)| size * ((d.dot(*b) - 0.55) / 0.45).max(0.0)).sum();
            *p = (d * (0.82 + out)).to_array();
        }
    }
    mesh.duplicate_vertices();
    mesh.compute_flat_normals();
    mesh
}

/// What a piece is made of (the shader's colours).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stuff {
    Soot = 0,
    Dirt = 1,
    Spray = 2,
}

/// One piece of an explosion.
#[derive(Component, Clone, Debug)]
struct Puff {
    stuff: Stuff,
    /// Seconds since it appeared (negative: not yet).
    age: f32,
    life: f32,
    vel: Vec3,
    /// How fast the air stops it (per second), and what pulls it down (m/s²; negative: it rises).
    drag: f32,
    gravity: f32,
    /// Its radius when it appears and when fully grown, metres.
    size: (f32, f32),
    /// Heat when it appears (1 = white-hot) and the part of its life it takes to cool.
    heat: f32,
    cools: f32,
    /// Drawn out along its path (sparks): how many times longer than wide.
    stretch: f32,
    seed: u8,
}

impl Puff {
    /// How hot, and how far broken up, 0..1.
    fn look(&self) -> (f32, f32) {
        let k = (self.age / self.life).clamp(0.0, 1.0);
        let heat = self.heat * (1.0 - k / self.cools).max(0.0);
        let gone = if self.stretch > 1.0 { 0.0 } else { ((k - 0.4) / 0.6).max(0.0) };
        (heat, gone)
    }

    /// Heat, how far gone, seed and stuff, a byte each (`puff.wesl` unpacks it).
    fn tag(&self) -> u32 {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
        let (heat, gone) = self.look();
        byte(heat) | byte(gone) << 8 | (self.seed as u32) << 16 | (self.stuff as u32) << 24
    }

    fn scale(&self) -> Vec3 {
        if self.age <= 0.0 {
            return Vec3::splat(0.001);
        }
        let k = (self.age / self.life).min(1.0);
        // Bursts out, then hardly grows; shrinks a little at the end. Sparks just burn down.
        let size = if self.stretch > 1.0 {
            self.size.0 * (1.0 - k)
        } else {
            self.size.0.lerp(self.size.1, 1.0 - (1.0 - k).powi(4)) * (1.0 - 0.35 * k * k * k)
        };
        Vec3::new(1.0, 1.0, self.stretch) * size.max(0.001)
    }
}

/// Small, quick random numbers (xorshift): only for looks.
struct Rng(u32);

impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.max(1);
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    fn direction(&mut self) -> Vec3 {
        let y = self.range(-1.0, 1.0);
        self.flat() * (1.0 - y * y).sqrt() + Vec3::Y * y
    }

    fn flat(&mut self) -> Vec3 {
        let a = self.range(0.0, core::f32::consts::TAU);
        Vec3::new(a.cos(), 0.0, a.sin())
    }

    fn seed(&mut self) -> u8 {
        (self.unit() * 255.0) as u8
    }
}

/// What an explosion went off on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Surface {
    Air,
    Ground,
    Water,
}

fn surface(at: Vec3, radius: f32) -> Surface {
    let above = |y: f32, most: f32| (-1.0..most).contains(&(at.y - y));
    match shared::terrain::water_level(at.x, at.z) {
        // (Shots burst right at the surface; any higher and it's on a bridge.)
        Some(level) if above(level, 0.6) => Surface::Water,
        None if above(shared::terrain::height(at.x, at.z), radius * 0.5) => Surface::Ground,
        _ => Surface::Air,
    }
}

/// The pieces of an explosion of radius `r`, and where each starts (from its centre).
fn burst(r: f32, on: Surface, rng: &mut Rng) -> Vec<(Vec3, Puff)> {
    let many = |base: f32, per_metre: f32| (base + per_metre * r) as usize;
    // Bigger ones take longer to clear.
    let slow = (r / 6.0).sqrt().clamp(0.6, 1.2);
    let mut out = Vec::new();
    let puff = Puff {
        stuff: Stuff::Soot,
        age: 0.0,
        life: 1.0,
        vel: Vec3::ZERO,
        drag: 5.0,
        gravity: 0.0,
        size: (0.1 * r, 0.3 * r),
        heat: 1.0,
        cools: 0.5,
        stretch: 1.0,
        seed: 0,
    };
    // The core.
    out.push((Vec3::ZERO, Puff { life: 0.16, size: (0.3 * r, 0.6 * r), cools: 4.0, ..puff.clone() }));
    // Fire (upwards more than down: half of it would be in the ground).
    for _ in 0..many(6.0, 1.6) {
        let mut dir = rng.direction();
        if on != Surface::Air {
            dir.y = dir.y.abs() * 0.9;
        }
        let size = rng.range(0.14, 0.29) * r;
        out.push((
            dir * 0.12 * r,
            Puff {
                vel: dir * rng.range(1.2, 2.9) * r,
                gravity: -0.35 * r,
                size: (size * 0.5, size),
                life: rng.range(0.65, 1.15) * slow,
                heat: rng.range(0.85, 1.0),
                cools: rng.range(0.45, 0.7),
                seed: rng.seed(),
                ..puff
            },
        ));
    }
    // Smoke.
    for _ in 0..many(4.0, 1.5) {
        let side = rng.flat() * rng.range(0.0, 1.1) * r;
        let size = rng.range(0.14, 0.27) * r;
        out.push((
            side * 0.3 + Vec3::Y * 0.1 * r,
            Puff {
                age: -rng.range(0.05, 0.22),
                vel: side + Vec3::Y * rng.range(0.9, 2.4) * r,
                drag: 2.6,
                gravity: -0.6 * r,
                size: (size * 0.5, size),
                life: rng.range(1.2, 2.0) * slow,
                heat: rng.range(0.4, 0.65),
                cools: 0.3,
                seed: rng.seed(),
                ..puff
            },
        ));
    }
    // Sparks.
    for _ in 0..many(3.0, 1.5) {
        let mut dir = rng.direction();
        dir.y = dir.y.abs() + 0.15;
        out.push((
            dir * 0.2 * r,
            Puff {
                vel: dir * rng.range(2.5, 5.0) * r,
                drag: 1.2,
                gravity: 14.0,
                size: (rng.range(0.03, 0.055) + 0.004 * r, 0.0),
                life: rng.range(0.4, 0.9),
                heat: 0.9,
                cools: 2.0,
                stretch: 9.0,
                ..puff
            },
        ));
    }
    let stuff = match on {
        Surface::Air => return out,
        Surface::Ground => Stuff::Dirt,
        Surface::Water => Stuff::Spray,
    };
    // A ring rolling out along the ground (or a crown of spray, thrown up more).
    let count = many(7.0, 1.4);
    let turn = rng.unit();
    for i in 0..count {
        let a = (i as f32 + turn + rng.range(-0.3, 0.3)) / count as f32 * core::f32::consts::TAU;
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let size = rng.range(0.09, 0.18) * r;
        let (out_v, up) = if on == Surface::Water { (1.5, rng.range(2.0, 3.2)) } else { (rng.range(2.6, 3.8), 0.35) };
        out.push((
            dir * 0.2 * r + Vec3::Y * 0.05 * r,
            Puff {
                stuff,
                vel: (dir * out_v + Vec3::Y * up) * r,
                drag: 4.0,
                gravity: if on == Surface::Water { 9.0 } else { 0.0 },
                size: (size * 0.4, size),
                life: rng.range(0.7, 1.2) * slow,
                heat: 0.0,
                seed: rng.seed(),
                ..puff
            },
        ));
    }
    // Clods (or drops).
    for _ in 0..many(3.0, 1.0) {
        let dir = (rng.flat() + Vec3::Y * rng.range(0.8, 2.0)).normalize();
        let size = rng.range(0.012, 0.03) * r + 0.03;
        out.push((
            dir * 0.15 * r,
            Puff {
                stuff,
                vel: dir * (rng.range(1.2, 2.2) * r + 3.0),
                drag: 0.4,
                gravity: 16.0,
                size: (size, size),
                life: rng.range(0.7, 1.1),
                heat: 0.0,
                seed: rng.seed(),
                ..puff
            },
        ));
    }
    out
}

/// At most this many pieces about at once; past it, new explosions are only a core and a flash.
const MAX_PUFFS: usize = 600;
/// Fires stop adding to them past this, to leave room for explosions.
const MAX_FIRE_PUFFS: usize = 380;


fn spawn_explosions(
    mut receivers: Query<&mut MessageReceiver<Exploded>, With<Client>>,
    assets: Res<PuffAssets>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    camera: Query<&GlobalTransform, With<crate::player::FpsCamera>>,
    mut shake: Option<ResMut<crate::player::Shake>>,
    effects: Option<Res<crate::effects::EffectAssets>>,
    scorches: crate::effects::ScorchQuery,
    flashes: crate::effects::FlashQuery,
    puffs: Query<(), With<Puff>>,
    mut count: Local<u32>,
    (time, mut blasts, fades): (Res<Time>, ResMut<Blasts>, Option<Res<crate::effects::FadeAssets>>),
    mut commands: Commands,
) {
    blasts.0.retain_mut(|b| {
        b.1 += time.delta_secs();
        b.1 < 0.6
    });
    let (mut scorch_count, mut flash_count, mut puff_count) = (scorches.iter().count(), flashes.iter().count(), puffs.iter().count());
    for mut r in &mut receivers {
        for e in r.receive() {
            blasts.0.push((e.at, 0.0));
            if let Some(fades) = &fades {
                crate::effects::shockwave(&mut commands, fades, e.at, e.radius);
            }
            // A flash of light, and a scorch mark if it was on the ground.
            crate::effects::flash(
                &mut commands,
                e.at + Vec3::Y * 0.5,
                Color::srgb(1.0, 0.62, 0.3),
                e.radius * e.radius * 60_000.0,
                e.radius * 5.0,
                0.45,
                flash_count,
            );
            flash_count += 1;
            if let Some(effects) = &effects {
                crate::effects::scorch(&mut commands, effects, e.at, e.radius, scorch_count);
                scorch_count += 1;
            }
            // Close enough, it rattles the view.
            if let (Some(shake), Ok(eye)) = (&mut shake, camera.single()) {
                shake.blast(e.at, e.radius, eye.translation());
            }
            // Smaller blasts (grenades, mines) sound a little higher and lighter.
            sfx.write(
                crate::sound::PlaySfx::at(crate::sound::Sfx::Explosion, e.at)
                    .speed((7.0 / e.radius).clamp(0.85, 1.25))
                    .volume((e.radius / 6.0).clamp(0.7, 1.3)),
            );

            *count = count.wrapping_add(1);
            let mut rng = Rng(count.wrapping_mul(0x9e37_79b9));
            let mut pieces = burst(e.radius, surface(e.at, e.radius), &mut rng);
            if puff_count + pieces.len() > MAX_PUFFS {
                pieces.truncate(1);
            }
            puff_count += pieces.len();
            for (i, (offset, puff)) in pieces.into_iter().enumerate() {
                commands.spawn((
                    Mesh3d(assets.lumps[i % assets.lumps.len()].clone()),
                    MeshMaterial3d(assets.material.clone()),
                    MeshTag::new(puff.tag()),
                    Transform::from_translation(e.at + offset)
                        .with_rotation(Quat::from_axis_angle(rng.direction(), rng.range(0.0, 3.0)))
                        .with_scale(puff.scale()),
                    NotShadowCaster,
                    puff,
                ));
            }
        }
    }
}

/// A few sparks off whatever a shot hit, thrown back the way it came.
pub fn sparks(commands: &mut Commands, assets: &PuffAssets, at: Vec3, back: Vec3, count: u32, seed: u32) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
    for i in 0..count {
        let dir = (back + rng.direction() * 0.9 + Vec3::Y * 0.3).normalize_or(Vec3::Y);
        let puff = Puff {
            stuff: Stuff::Soot,
            age: 0.0,
            life: rng.range(0.15, 0.4),
            vel: dir * rng.range(4.0, 11.0),
            drag: 1.5,
            gravity: 14.0,
            size: (rng.range(0.012, 0.022), 0.0),
            heat: 0.85,
            cools: 2.0,
            stretch: 9.0,
            seed: 0,
        };
        launch(commands, assets, i as usize, at + back * 0.05, puff, Quat::IDENTITY);
    }
}

fn launch(commands: &mut Commands, assets: &PuffAssets, i: usize, at: Vec3, puff: Puff, rotation: Quat) {
    commands.spawn((
        Mesh3d(assets.lumps[i % assets.lumps.len()].clone()),
        MeshMaterial3d(assets.material.clone()),
        MeshTag::new(puff.tag()),
        Transform::from_translation(at).with_rotation(rotation).with_scale(puff.scale()),
        NotShadowCaster,
        puff,
    ));
}

/// Keep the fires going.
fn burn(
    time: Res<Time>,
    assets: Res<PuffAssets>,
    mut fires: Query<(&mut Burning, &GlobalTransform)>,
    puffs: Query<(), With<Puff>>,
    mut count: Local<u32>,
    mut commands: Commands,
) {
    let mut about = puffs.iter().count();
    for (mut fire, at) in &mut fires {
        fire.left -= time.delta_secs();
        fire.next -= time.delta_secs();
        if fire.left <= 0.0 || fire.next > 0.0 || about > MAX_FIRE_PUFFS {
            continue;
        }
        *count = count.wrapping_add(1);
        about += 2;
        let mut rng = Rng(count.wrapping_mul(0x9e37_79b9) | 1);
        let big = fire.size > 1.0;
        fire.next = if big { 0.2 } else { 0.09 };
        let s = fire.size.min(2.0);
        let at = at.translation();
        let turn = Quat::from_axis_angle(rng.direction(), rng.range(0.0, 3.0));
        let flame = Puff {
            stuff: Stuff::Soot,
            age: 0.0,
            life: rng.range(0.5, 0.9),
            vel: rng.flat() * 0.4 + Vec3::Y * rng.range(1.2, 2.4),
            drag: 0.8,
            gravity: -1.0,
            size: (0.22 * s, 0.38 * s),
            heat: rng.range(0.6, 0.85),
            cools: 0.9,
            stretch: 1.0,
            seed: rng.seed(),
        };
        launch(&mut commands, &assets, *count as usize, at + rng.flat() * rng.range(0.0, 0.7) * s, flame.clone(), turn);
        if big {
            // The column: starts above people's heads, leans with the wind, climbs for seconds.
            let smoke = Puff {
                life: rng.range(6.0, 8.0),
                vel: Vec3::new(1.3, 0.0, 0.6) + rng.flat() * 0.5 + Vec3::Y * rng.range(4.5, 6.0),
                drag: 0.02,
                gravity: 0.0,
                size: (0.5 * s, rng.range(1.5, 2.3) * s),
                heat: 0.25,
                cools: 0.06,
                seed: rng.seed(),
                ..flame
            };
            launch(&mut commands, &assets, *count as usize + 1, at + Vec3::Y * 2.2, smoke, turn);
        }
    }
}

fn fly_puffs(time: Res<Time>, mut q: Query<(Entity, &mut Puff, &mut Transform, &mut MeshTag)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (entity, mut p, mut t, mut tag) in &mut q {
        p.age += dt;
        if p.age >= p.life {
            commands.entity(entity).despawn();
            continue;
        }
        if p.age > 0.0 {
            let slowed = (-p.drag * dt).exp();
            p.vel = p.vel * slowed - Vec3::Y * p.gravity * dt;
            t.translation += p.vel * dt;
            if p.stretch > 1.0 {
                t.look_to(p.vel, Vec3::Y);
            }
        }
        t.scale = p.scale();
        tag.set_if_neq(MeshTag::new(p.tag()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_are_bounded_and_clear_quickly() {
        for r in [1.8, 3.0, 6.0, 8.0] {
            for on in [Surface::Air, Surface::Ground, Surface::Water] {
                let pieces = burst(r, on, &mut Rng(7));
                assert!((10..=80).contains(&pieces.len()), "{} pieces at {r} m", pieces.len());
                for (_, p) in &pieces {
                    assert!(p.life - p.age < 2.7, "{p:?} hangs about too long");
                    assert!(p.scale().is_finite() && p.scale().min_element() > 0.0);
                }
                // What it hits decides what's thrown up.
                assert_eq!(pieces.iter().any(|(_, p)| p.stuff == Stuff::Dirt), on == Surface::Ground);
                assert_eq!(pieces.iter().any(|(_, p)| p.stuff == Stuff::Spray), on == Surface::Water);
            }
        }
    }

    #[test]
    fn only_a_blast_at_the_surface_splashes() {
        // The middle of Highlands' west river, away from the bridges.
        let (x, z) = (-118.5, -30.0);
        let level = shared::terrain::water_level(x, z).expect("the river");
        assert_eq!(surface(Vec3::new(x, level, z), 4.5), Surface::Water);
        assert_eq!(surface(Vec3::new(x, level + 1.5, z), 4.5), Surface::Air);
        let dry = shared::map::test_range();
        assert_eq!(surface(dry, 4.5), Surface::Ground);
        assert_eq!(surface(dry + Vec3::Y * 10.0, 4.5), Surface::Air);
    }

    #[test]
    fn puffs_cool_then_break_up() {
        let (_, mut p) = burst(6.0, Surface::Air, &mut Rng(7)).swap_remove(1);
        let (hot, whole) = p.look();
        p.age = p.life * 0.99;
        let (cold, gone) = p.look();
        assert!(hot > 0.8 && whole == 0.0 && cold == 0.0 && gone > 0.9);
        assert_eq!(p.tag() >> 24, Stuff::Soot as u32);
        assert_eq!((p.tag() >> 16) & 255, p.seed as u32);
    }
}

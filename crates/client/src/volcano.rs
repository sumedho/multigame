//! A volcano out at sea, beyond the mouth of the lagoon (`Landmark::Volcano`): lava running down its
//! sides, a tall plume leaning on the wind, and now and then a burst of fire from the crater whose
//! boom comes in a couple of seconds later. Cosmetic only, far outside the map; its light is baked,
//! like the wreck's.

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use core::f32::consts::TAU;

use crate::clouds::{Facets, facet_material, lump};
use crate::look::{Landmark, look};
use crate::sky::{baked_light, hash, horizon_towards};
use crate::sound::{PlaySfx, Sfx};
use crate::story::Story;

pub struct VolcanoPlugin;

impl Plugin for VolcanoPlugin {
    fn build(&self, app: &mut App) {
        if look().landmark == Landmark::Volcano {
            app.add_systems(Startup, spawn).add_systems(Update, (smoke, erupt));
        }
    }
}

/// Its foot, at sea level. (The camera sees 1000 m: the far side of the map is 230 m the other way.)
pub const CENTRE: Vec3 = Vec3::new(0.0, 0.0, -610.0);
const HEIGHT: f32 = 235.0;
/// Its radius at the waterline, and the crater's.
const FOOT: f32 = 250.0;
const CRATER: f32 = 27.0;
const HAZE: f32 = 0.24;

const SPOKES: usize = 56;
const ROWS: usize = 11;

/// The surface at a spoke (any number: it wraps) and a fraction of the way down from the rim.
fn slope(spoke: f32, down: f32) -> Vec3 {
    let a = spoke / SPOKES as f32 * TAU;
    // Gullies: spokes alternately proud and sunk, most of all half way down; and a ragged rim.
    let k = spoke.rem_euclid(SPOKES as f32);
    let own = |i: usize| hash((i % SPOKES) as u32 * 13 + 7_000) - 0.5;
    let rough = own(k as usize) + (own(k as usize + 1) - own(k as usize)) * k.fract();
    let mid = (down * (1.0 - down) * 4.0).max(0.0);
    let r = CRATER + (FOOT - CRATER) * down * (1.0 + 0.10 * rough * mid);
    let y = HEIGHT * (1.0 - down).powf(1.75) * (1.0 + 0.16 * rough * mid) + 14.0 * rough * (1.0 - down).powi(8);
    // (Runs on under the water, so the shore's a clean line.)
    let y = if down >= 1.0 { -30.0 } else { y };
    CENTRE + Vec3::new(a.cos() * r, y, a.sin() * r)
}

fn mountain() -> Mesh {
    let mut out = Facets::default();
    let srgb = |v: Vec3| LinearRgba::from(Color::srgb(v.x, v.y, v.z));
    let (basalt, ash, green) = (srgb(Vec3::new(0.27, 0.23, 0.25)), srgb(Vec3::new(0.44, 0.38, 0.37)), srgb(look().mountains[0]));
    for s in 0..SPOKES {
        for r in 0..ROWS {
            let at = |ds: usize, dr: usize| slope((s + ds) as f32, (r + dr) as f32 / ROWS as f32);
            let q = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
            let down = (r as f32 + 0.5) / ROWS as f32;
            for (i, t) in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]].into_iter().enumerate() {
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                let n = if n.y < 0.0 { -n } else { n };
                let own = hash((s * 97 + r * 7 + i) as u32 + 8_000);
                let base = if down + (own - 0.5) * 0.18 > 0.62 {
                    green
                } else {
                    ash.mix(&basalt, (down * 1.6 + (own - 0.5) * 0.5).clamp(0.0, 1.0))
                };
                out.tri(t, baked_light(base, n).mix(&horizon_towards(t[0]), HAZE));
            }
        }
        // The crater: a glowing bowl.
        let rim = [slope(s as f32, 0.0), slope(s as f32 + 1.0, 0.0)];
        let floor = CENTRE + Vec3::Y * (HEIGHT - 26.0);
        out.shaded([rim[0], rim[1], floor], [LinearRgba::rgb(0.5, 0.10, 0.04), LinearRgba::rgb(0.5, 0.10, 0.04), LinearRgba::rgb(9.0, 2.6, 0.4)]);
    }
    // Lava, down the side that faces the map: hot at the top, crusting over below.
    for (i, (spoke, long)) in [(9.3f32, 0.62f32), (13.2, 0.88), (14.6, 0.45), (18.4, 0.70), (6.0, 0.36)].into_iter().enumerate() {
        let steps = 26;
        let path = |k: usize| {
            let down = long * k as f32 / steps as f32;
            let wander = (down * 17.0 + i as f32 * 2.1).sin() * 0.28 + (down * 41.0 + i as f32).sin() * 0.10;
            (spoke + wander, down)
        };
        for k in 0..steps {
            let ((s0, d0), (s1, d1)) = (path(k), path(k + 1));
            // (In spokes, so it widens downhill with the slope; and tapers off at the end.)
            let wide = |d: f32| 0.34 / (0.6 + 6.0 * d) * (1.0 - (d / long).powi(4)) + 0.02;
            let corner = |s: f32, d: f32| slope(s, d) + Vec3::new(0.0, 1.6, 2.2);
            let q = [corner(s0 - wide(d0), d0), corner(s0 + wide(d0), d0), corner(s1 + wide(d1), d1), corner(s1 - wide(d1), d1)];
            let hot = |d: f32| {
                let t = d / long;
                LinearRgba::rgb(8.0, 2.4, 0.35).mix(&LinearRgba::rgb(1.5, 0.16, 0.05), t.powf(0.7))
            };
            out.shaded([q[0], q[1], q[2]], [hot(d0), hot(d0), hot(d1)]);
            out.shaded([q[0], q[2], q[3]], [hot(d0), hot(d1), hot(d1)]);
        }
    }
    out.mesh()
}

/// A lump of the plume: how far through its climb it starts (0..1), and a number of its own (0..1).
#[derive(Component)]
struct Smoke(f32, f32);

/// A lump of lava thrown out of the crater, by number.
#[derive(Component)]
struct Bomb(u32);

const PUFFS: u32 = 46;
const BOMBS: u32 = 16;
/// Seconds from the crater to the top of the plume.
const CLIMB: f32 = 95.0;
/// Seconds from one burst to the next (and in a round's last push), and how long one goes on.
const EVERY: f32 = 48.0;
const EVERY_PUSH: f32 = 14.0;
const BURST: f32 = 9.0;

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(facet_material());
    commands.spawn((Name::new("Volcano"), Mesh3d(meshes.add(mountain())), MeshMaterial3d(material.clone()), NotShadowCaster, NotShadowReceiver));
    let haze = horizon_towards(CENTRE);
    let shades = [0.30f32, 0.42].map(|grey| {
        let mut puff = Facets::default();
        for t in lump(2, 5 + (grey * 100.0) as u32, -2.0) {
            let n = (t[0] + t[1] + t[2]).normalize_or_zero();
            puff.tri(t, baked_light(LinearRgba::rgb(grey, grey * 0.95, grey * 0.98), n).mix(&haze, 0.25));
        }
        meshes.add(puff.mesh())
    });
    for i in 0..PUFFS {
        commands.spawn((
            Name::new("Plume"),
            Smoke(i as f32 / PUFFS as f32, hash(i + 40)),
            Mesh3d(shades[i as usize % 2].clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_scale(Vec3::ZERO),
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
    let lava = materials.add(StandardMaterial { base_color: LinearRgba::rgb(14.0, 4.5, 0.7).into(), unlit: true, fog_enabled: false, ..default() });
    let bomb = meshes.add(Sphere::new(1.0).mesh().ico(1).expect("a valid icosphere"));
    for i in 0..BOMBS {
        commands.spawn((Name::new("Lava bomb"), Bomb(i), Mesh3d(bomb.clone()), MeshMaterial3d(lava.clone()), Transform::from_scale(Vec3::ZERO), NotShadowCaster));
    }
}

/// Straight up out of the crater, then away east on the wind, swelling as it goes.
fn smoke(time: Res<Time>, mut puffs: Query<(&Smoke, &mut Transform)>) {
    for (s, mut t) in &mut puffs {
        let k = (s.0 + time.elapsed_secs() / CLIMB).fract();
        let side = (s.1 * 57.0).sin();
        let wobble = s.1 * 2.0 - 1.0;
        t.translation = CENTRE + Vec3::new(230.0 * k.powf(1.7) + wobble * 46.0 * k, HEIGHT - 14.0 + 225.0 * k.powf(0.8) + side * 24.0 * k, side * 34.0 * k);
        let fade = (1.0 - ((k - 0.72) / 0.28).max(0.0).powi(2)) * (k * 14.0).min(1.0);
        t.scale = Vec3::splat((17.0 + 42.0 * k) * (0.6 + 0.6 * s.1) * fade);
    }
}

/// Seconds since the last burst began, and which it was.
struct Burst(f32, u32);

impl Default for Burst {
    fn default() -> Self {
        // (The first a few seconds in.)
        Self(EVERY - 6.0, 0)
    }
}

fn erupt(time: Res<Time>, story: Res<Story>, mut bombs: Query<(&Bomb, &mut Transform)>, mut now: Local<Burst>, mut out: MessageWriter<PlaySfx>) {
    now.0 += time.delta_secs();
    if now.0 >= if story.last_push { EVERY_PUSH } else { EVERY } {
        *now = Burst(0.0, now.1 + 1);
        let volume = if story.last_push { 1.5 } else { 1.1 };
        out.write(PlaySfx::at(Sfx::Thunder, CENTRE + Vec3::Y * (HEIGHT + 20.0)).speed(0.7).volume(volume));
    }
    let Burst(into, burst) = *now;
    for (Bomb(i), mut t) in &mut bombs {
        // Each is thrown every couple of seconds while it lasts, a different way each time.
        let flight = 5.2;
        let since = into - hash(i + 90) * 4.0;
        let throw = (since / flight).floor();
        let age = since - throw * flight;
        if burst == 0 || since < 0.0 || into - age > BURST {
            t.scale = Vec3::ZERO;
            continue;
        }
        let r = |k: u32| hash(i * 31 + throw as u32 * 7 + burst * 101 + k);
        let a = r(1) * TAU;
        let v = Vec3::new(a.cos() * 13.0 * r(2), 34.0 + 22.0 * r(3), a.sin() * 13.0 * r(2));
        t.translation = CENTRE + Vec3::Y * (HEIGHT - 10.0) + v * age - Vec3::Y * 7.0 * age * age;
        t.scale = Vec3::splat((1.6 + 2.2 * r(4)) * (1.0 - age / flight).sqrt());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stands_clear_of_the_map_and_in_sight() {
        let half = shared::map::parse(shared::map::map_json("atoll").unwrap()).unwrap().half_size;
        assert!(CENTRE.z + FOOT < -half, "it comes ashore on the map");
        assert!(half - CENTRE.z + FOOT < 1_200.0);
        // Seen whole from the far side of the island: the camera's far plane is 1000 m.
        assert!((CENTRE + Vec3::Y * HEIGHT - Vec3::new(0.0, 14.0, 160.0)).length() < 900.0);
        // The surface wraps round without a seam.
        assert!(slope(0.0, 0.4).distance(slope(SPOKES as f32, 0.4)) < 0.5);
    }
}

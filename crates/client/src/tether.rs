//! An orbital tether (`Landmark::Tether`): a tower rising out of the sea to the north, straight up
//! into the storm, where the clouds turn slowly round it. Beacons blink on it and cars climb it.
//! Cosmetic only, far outside the map; its light is baked, like the wreck's.

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use core::f32::consts::{FRAC_PI_2, TAU};

use crate::clouds::{Facets, facet_material, lump};
use crate::look::{Landmark, look};
use crate::sky::{hash, horizon_towards};
use crate::wreck::{DARK, HULL, Hull};

pub struct TetherPlugin;

impl Plugin for TetherPlugin {
    fn build(&self, app: &mut App) {
        if look().landmark == Landmark::Tether {
            app.add_systems(Startup, spawn).add_systems(Update, (turn, blink, climb));
        }
    }
}

pub const CENTRE: Vec3 = Vec3::new(0.0, 0.0, -500.0);
/// Where it goes into the clouds.
const CLOUDS: f32 = 300.0;
const HAZE: f32 = 0.16;
/// The heights of its decks.
const DECKS: [f32; 5] = [70.0, 118.0, 166.0, 214.0, 262.0];

const WINDOW: LinearRgba = LinearRgba::rgb(3.4, 2.5, 1.3);

/// The collar of cloud round the top.
#[derive(Component)]
struct Collar(f32);

/// A warning light, by number.
#[derive(Component)]
struct Beacon(u32);

#[derive(Component)]
struct Car(u32);

fn tower() -> Mesh {
    // `loft` goes along x: stood on end, that's up.
    let upright = Transform::from_translation(CENTRE).with_rotation(Quat::from_rotation_z(FRAC_PI_2));
    let mut h = Hull { out: Facets::default(), place: upright, haze: HAZE };
    // (x up, then half width in z, then from and to across.)
    let taper = |y: f32| 19.0 - 9.0 * (y / CLOUDS);
    let rows: Vec<[f32; 4]> = (0..=6).map(|i| i as f32 * (CLOUDS + 40.0) / 6.0).map(|y| [y - 6.0, taper(y), -taper(y), taper(y)]).collect();
    h.loft(&rows, 2_000);
    // The foot: a wide drum standing in the sea, and a harbour deck round it.
    h.loft(&[[-10.0, 58.0, -58.0, 58.0], [14.0, 54.0, -54.0, 54.0], [22.0, 40.0, -40.0, 40.0], [46.0, 24.0, -24.0, 24.0]], 2_300);
    h.place = Transform::from_translation(CENTRE);
    h.cuboid(Vec3::new(0.0, 5.0, 0.0), Vec3::new(92.0, 3.0, 30.0), HULL * 0.8);
    for x in [-84.0f32, 84.0] {
        h.cuboid(Vec3::new(x, 16.0, 0.0), Vec3::new(6.0, 12.0, 10.0), HULL);
        // Cranes.
        h.cuboid(Vec3::new(x, 44.0, 0.0), Vec3::new(1.4, 20.0, 1.4), DARK);
        h.cuboid(Vec3::new(x - x.signum() * 10.0, 62.0, 0.0), Vec3::new(20.0, 1.2, 1.2), DARK);
    }
    // Decks: a ring of plating with lit windows on the side facing us.
    for (i, y) in DECKS.into_iter().enumerate() {
        let r = taper(y) + 8.0;
        h.cuboid(Vec3::new(0.0, y, 0.0), Vec3::new(r, 3.2, r), HULL * 0.9);
        h.cuboid(Vec3::new(0.0, y - 5.0, 0.0), Vec3::new(r - 4.0, 2.0, r - 4.0), DARK);
        for k in 0..9 {
            if hash(i as u32 * 40 + k + 500) < 0.75 {
                h.lamp(Vec3::new((k as f32 - 4.0) * r * 0.21, y + 0.4, 0.0), Vec3::new(1.3, 0.8, r + 0.3), WINDOW);
            }
        }
    }
    // Four stays, out to anchors in the sea.
    for (x, z) in [(-1.0f32, 0.5f32), (1.0, 0.5), (-0.8, -0.8), (0.8, -0.8)] {
        let (top, foot) = (CENTRE + Vec3::new(x * 10.0, 236.0, z * 10.0), CENTRE + Vec3::new(x * 175.0, -4.0, z * 175.0));
        let along = foot - top;
        h.place = Transform::from_translation((top + foot) / 2.0).with_rotation(Quat::from_rotation_arc(Vec3::X, along.normalize()));
        h.cuboid(Vec3::ZERO, Vec3::new(along.length() / 2.0, 1.3, 1.3), DARK);
        h.place = Transform::from_translation(foot);
        h.cuboid(Vec3::Y * 6.0, Vec3::new(9.0, 9.0, 9.0), HULL * 0.8);
    }
    h.out.mesh()
}

/// Lumps of storm cloud round the tower where it goes in, in a slow whirl.
fn collar(inner: bool) -> Mesh {
    let mut out = Facets::default();
    let [lit, shade] = look().cloud.map(LinearRgba::from);
    let (count, near, far) = if inner { (15, 16.0, 46.0) } else { (26, 55.0, 150.0) };
    for i in 0..count {
        let k = i * 11 + if inner { 0 } else { 600 };
        let a = (i as f32 + hash(k)) / count as f32 * TAU;
        let d = near + (far - near) * hash(k + 1);
        let size = Vec3::new(1.5, 0.5, 1.0) * (17.0 + 15.0 * hash(k + 2)) * if inner { 0.85 } else { 1.4 };
        // Higher further out: a dish, seen from below.
        let at = Vec3::new(a.cos() * d, if inner { 0.0 } else { 14.0 } + 0.16 * d + 10.0 * hash(k + 3), a.sin() * d);
        let turn = Quat::from_rotation_y(-a + FRAC_PI_2);
        for t in lump(2, k + 3, -0.6) {
            let p = t.map(|v| at + turn * (v * size));
            let n = turn * ((t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero());
            let n = if n.dot(turn * (t[0] + t[1] + t[2])) < 0.0 { -n } else { n };
            let light = (0.42 + 0.35 * n.y + 0.25 * n.dot(look().sun.normalize())).clamp(0.0, 1.0);
            out.tri(p, shade.mix(&lit, light).mix(&horizon_towards(CENTRE), 0.04));
        }
    }
    out.mesh()
}

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(facet_material());
    commands.spawn((Name::new("Tether"), Mesh3d(meshes.add(tower())), MeshMaterial3d(material.clone()), NotShadowCaster, NotShadowReceiver));
    for (inner, speed) in [(true, 0.035), (false, 0.016)] {
        let at = Transform::from_translation(CENTRE + Vec3::Y * (CLOUDS - 12.0));
        commands.spawn((Name::new("Storm collar"), Collar(speed), Mesh3d(meshes.add(collar(inner))), MeshMaterial3d(material.clone()), at, NotShadowCaster, NotShadowReceiver));
    }
    let mut glow = |c: LinearRgba| materials.add(StandardMaterial { base_color: c.into(), unlit: true, fog_enabled: false, ..default() });
    let (red, white) = (glow(LinearRgba::rgb(16.0, 0.8, 0.4)), glow(LinearRgba::rgb(4.0, 7.0, 9.0)));
    let ball = meshes.add(Sphere::new(1.0).mesh().ico(1).expect("a valid icosphere"));
    for (i, y) in DECKS.into_iter().enumerate() {
        for x in [-1.0f32, 1.0] {
            let at = CENTRE + Vec3::new(x * (30.0 - 9.0 * y / CLOUDS), y + 5.0, 6.0);
            commands.spawn((Beacon(i as u32), Mesh3d(ball.clone()), MeshMaterial3d(red.clone()), Transform::from_translation(at), NotShadowCaster));
        }
    }
    let car = meshes.add(Cuboid::new(5.0, 9.0, 3.0));
    for i in 0..3 {
        commands.spawn((Car(i), Mesh3d(car.clone()), MeshMaterial3d(white.clone()), Transform::default(), NotShadowCaster));
    }
}

fn turn(time: Res<Time>, mut collars: Query<(&Collar, &mut Transform)>) {
    for (c, mut t) in &mut collars {
        t.rotation = Quat::from_rotation_y(-time.elapsed_secs() * c.0);
    }
}

/// The beacons light in turn, from the bottom up.
fn blink(time: Res<Time>, mut beacons: Query<(&Beacon, &mut Transform)>) {
    for (b, mut t) in &mut beacons {
        let phase = (time.elapsed_secs() / 3.2 - b.0 as f32 * 0.09).rem_euclid(1.0);
        t.scale = Vec3::splat(0.5 + 1.9 * (1.0 - phase * 4.0).max(0.0));
    }
}

fn climb(time: Res<Time>, mut cars: Query<(&Car, &mut Transform)>) {
    for (c, mut t) in &mut cars {
        // Two going up and one coming down, 60 s each way.
        let k = (time.elapsed_secs() / 60.0 + c.0 as f32 * 0.37).fract();
        let k = if c.0 == 1 { 1.0 - k } else { k };
        let y = 40.0 + (CLOUDS - 20.0) * k;
        t.translation = CENTRE + Vec3::new((c.0 as f32 - 1.0) * 6.5, y, 20.5 - 9.0 * y / CLOUDS);
    }
}

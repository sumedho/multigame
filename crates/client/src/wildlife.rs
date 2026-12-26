//! Small moving things that make a map feel lived in: flocks wheeling overhead, and motes drifting
//! on the wind round the camera. Cosmetic only, of the kind that goes with the map's plants (`Look::flora`).

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::clouds::Facets;
use crate::look::{Flora, look};
use crate::player::FpsCamera;
use crate::sky::hash;

pub struct WildlifePlugin;

impl Plugin for WildlifePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(Update, (fly, drift));
    }
}

/// One of a flock, by its number.
#[derive(Component)]
struct Bird(u32);

#[derive(Component)]
struct Mote(u32);

const FLOCK: u32 = 9;
/// Motes fill a box this far (m) each way round the camera.
const MOTE_REACH: f32 = 14.0;

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    // How many flocks and motes, and their colours (motes glow).
    let (flocks, plumage, motes, glint) = match look().flora {
        Flora::Plum => (3, LinearRgba::rgb(0.045, 0.035, 0.05), 44, LinearRgba::rgb(1.6, 0.95, 0.45)),
        // Gulls.
        Flora::Palm => (4, LinearRgba::rgb(0.85, 0.87, 0.90), 18, LinearRgba::rgb(1.1, 1.1, 0.95)),
        // Only a few are out in this, and nothing drifts in the rain.
        Flora::Pine => (1, LinearRgba::rgb(0.03, 0.035, 0.045), 0, LinearRgba::BLACK),
    };
    let paint = |c: LinearRgba| StandardMaterial { base_color: c.into(), unlit: true, cull_mode: None, ..default() };
    // Body and two raised wings: squashing it up and down flaps them.
    let mut bird = Facets::default();
    let white = LinearRgba::WHITE;
    for side in [-1.0, 1.0] {
        let (nose, tail) = (Vec3::new(0.0, 0.0, -0.45), Vec3::new(0.0, 0.0, 0.4));
        let elbow = Vec3::new(side * 0.55, 0.32, -0.12);
        bird.tri([nose, tail, elbow], white);
        bird.tri([elbow, Vec3::new(side * 1.25, 0.30, 0.28), Vec3::new(side * 0.3, 0.17, 0.16)], white);
    }
    let bird = meshes.add(bird.mesh());
    let dark = materials.add(paint(plumage));
    for i in 0..FLOCK * flocks {
        commands.spawn((Bird(i), Mesh3d(bird.clone()), MeshMaterial3d(dark.clone()), Transform::default(), NotShadowCaster));
    }
    let mut mote = Facets::default();
    mote.tri([Vec3::new(-1.0, -0.6, 0.0), Vec3::new(1.0, -0.6, 0.0), Vec3::new(0.0, 1.0, 0.0)], white);
    let mote = meshes.add(mote.mesh());
    let gold = materials.add(paint(glint));
    for i in 0..motes {
        commands.spawn((Mote(i), Mesh3d(mote.clone()), MeshMaterial3d(gold.clone()), Transform::default(), NotShadowCaster));
    }
}

/// Each flock goes round a wide circle of its own, its birds strung out behind the first.
fn fly(time: Res<Time>, mut birds: Query<(&Bird, &mut Transform)>) {
    let now = time.elapsed_secs();
    for (Bird(i), mut t) in &mut birds {
        let (flock, place) = (i / FLOCK, i % FLOCK);
        let f = |k: u32| hash(flock * 71 + k);
        let centre = Vec3::new((f(1) - 0.5) * 160.0, 52.0 + 22.0 * f(2), (f(3) - 0.5) * 160.0);
        let radius = 45.0 + 40.0 * f(4);
        let way = if flock % 2 == 0 { 1.0 } else { -1.0 };
        // A ragged V: further back, further out.
        let rank = (place as f32 / 2.0).ceil();
        let side = if place % 2 == 0 { 1.0 } else { -1.0 };
        let at = |time: f32| {
            let a = way * (time * 9.0 - rank * 2.6) / radius;
            let r = radius + side * rank * 1.9;
            centre + Vec3::new(a.cos() * r, (time * 0.3 + rank * 0.4).sin() * 2.0, a.sin() * r)
        };
        let (here, next) = (at(now), at(now + 0.1));
        // Flap for a while, then glide.
        let beat = (now * 0.5 + place as f32 * 0.35).sin() > -0.3;
        let flap = if beat { (now * 11.0 + *i as f32 * 1.7).sin() } else { 0.35 };
        *t = Transform::from_translation(here).looking_at(next, Vec3::Y).with_scale(Vec3::new(1.0, flap, 1.0));
    }
}

/// Motes stay put in the world (but for the wind) and wrap round to the far side of the box as
/// the camera moves.
fn drift(time: Res<Time>, camera: Query<&GlobalTransform, With<FpsCamera>>, mut motes: Query<(&Mote, &mut Transform)>) {
    let Ok(camera) = camera.single() else {
        return;
    };
    let (eye, now) = (camera.translation(), time.elapsed_secs());
    for (Mote(i), mut t) in &mut motes {
        let r = |k: u32| hash(i * 17 + k + 3_000);
        let wind = Vec3::new(1.1, 0.12 * (r(4) - 0.4), 0.5) * now;
        let bob = Vec3::Y * (now * (0.4 + r(5)) + r(6) * 9.0).sin() * 0.5;
        let home = Vec3::new(r(1), r(2), r(3)) * 2.0 * MOTE_REACH + wind + bob;
        let off = (home - eye + MOTE_REACH).rem_euclid(Vec3::splat(2.0 * MOTE_REACH)) - MOTE_REACH;
        // Smaller towards the edge of the box, so none pop in or out; none right in your face.
        let near = off.length();
        let size = 0.017 * (1.0 - near / MOTE_REACH).clamp(0.0, 1.0).sqrt() * ((near - 0.8) / 1.5).clamp(0.0, 1.0);
        let spin = Quat::from_rotation_z(now * (r(7) - 0.5) * 3.0);
        *t = Transform::from_translation(eye + off).with_rotation(camera.rotation() * spin).with_scale(Vec3::splat(size.max(1e-4)));
    }
}

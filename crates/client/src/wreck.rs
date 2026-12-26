//! The wreck of a capital ship on the skyline: broken-backed, its stern in the air, lights still on
//! and smoking. Cosmetic only and far outside the map, on maps whose look asks for it
//! (`Look::landmark`); the mountains have a gap there (`sky::gap`). Its light is baked, like the
//! mountains'.

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use crate::clouds::{Facets, facet_material, lump};
use crate::look::{Landmark, look};
use crate::sky::{baked_light, hash, horizon_towards};

pub struct WreckPlugin;

impl Plugin for WreckPlugin {
    fn build(&self, app: &mut App) {
        if look().landmark == Landmark::Wreck {
            app.add_systems(Startup, spawn).add_systems(Update, smoke);
        }
    }
}

/// Where it lies: south of the map, a little west, so from most of the map the sun's by its stern.
pub const CENTRE: Vec3 = Vec3::new(-60.0, 72.0, 440.0);

/// How much of the evening haze is in front of it.
const HAZE: f32 = 0.09;
/// How much bigger it is than it's written below.
const SCALE: f32 = 1.25;

pub const HULL: Vec3 = Vec3::new(0.30, 0.31, 0.36);
pub const DARK: Vec3 = Vec3::new(0.16, 0.16, 0.20);
/// Lit windows, and fires inside (HDR, so they bloom).
const WINDOW: LinearRgba = LinearRgba::rgb(2.6, 3.6, 4.2);
const FIRE: LinearRgba = LinearRgba::rgb(7.0, 2.0, 0.4);

/// A ship's hull being built: facets with their light baked in.
pub struct Hull {
    pub out: Facets,
    /// Where the part being added goes in the world.
    pub place: Transform,
    /// How much haze is in front of it.
    pub haze: f32,
}

impl Hull {
    /// A flat piece (a quad), facing away from `inside`.
    fn quad(&mut self, q: [Vec3; 4], inside: Vec3, paint: Vec3) {
        let q = q.map(|p| self.place * p);
        let centre = (q[0] + q[1] + q[2] + q[3]) / 4.0;
        let mut n = (q[2] - q[0]).cross(q[3] - q[1]).normalize_or_zero();
        if n.dot(centre - self.place * inside) < 0.0 {
            n = -n;
        }
        let base = LinearRgba::from(Color::srgb(paint.x, paint.y, paint.z));
        self.raw(q, baked_light(base, n).mix(&horizon_towards(centre), self.haze * look().haze));
    }

    fn raw(&mut self, q: [Vec3; 4], c: LinearRgba) {
        self.out.tri([q[0], q[1], q[2]], c);
        self.out.tri([q[0], q[2], q[3]], c);
    }

    pub fn cuboid(&mut self, centre: Vec3, half: Vec3, paint: Vec3) {
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let corner = |a: f32, b: f32| {
                    let mut p = Vec3::ZERO;
                    p[axis] = side * half[axis];
                    p[u] = a * half[u];
                    p[v] = b * half[v];
                    centre + p
                };
                self.quad([corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], centre, paint);
            }
        }
    }

    /// A glowing cuboid.
    pub fn lamp(&mut self, centre: Vec3, half: Vec3, c: LinearRgba) {
        for z in [-1.0, 1.0] {
            let q = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| self.place * (centre + half * Vec3::new(x, y, z)));
            self.raw(q, c);
        }
    }

    /// Armour from section to section: (along, half width, bottom, top), in plates of varied tint.
    pub fn loft(&mut self, sections: &[[f32; 4]], seed: u32) {
        let outline = |[x, w, lo, hi]: [f32; 4]| {
            let h = hi - lo;
            [(-0.45, 0.0), (-1.0, 0.38), (-0.92, 0.62), (-0.5, 1.0), (0.5, 1.0), (0.92, 0.62), (1.0, 0.38), (0.45, 0.0)]
                .map(|(z, y)| Vec3::new(x, lo + h * y, z * w))
        };
        let mut k = seed;
        for pair in sections.windows(2) {
            let steps = ((pair[1][0] - pair[0][0]) / 11.0).ceil().max(1.0) as usize;
            let between = |t: f32| core::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * t);
            for s in 0..steps {
                let (a, b) = (outline(between(s as f32 / steps as f32)), outline(between((s + 1) as f32 / steps as f32)));
                let inside = (a[0] + a[3] + b[4] + b[7]) / 4.0;
                for i in 0..8 {
                    let j = (i + 1) % 8;
                    k += 1;
                    let tint = 0.82 + 0.36 * hash(k);
                    let paint = if hash(k + 5_000) < 0.12 { DARK } else { HULL * tint };
                    self.quad([a[i], b[i], b[j], a[j]], inside, paint);
                }
            }
        }
        // Closed at both ends (dark: at the break you look into it).
        for end in [sections[0], sections[sections.len() - 1]] {
            let o = outline(end);
            let inside = Vec3::new(0.0, (end[2] + end[3]) / 2.0, 0.0);
            for i in 1..7 {
                self.quad([o[0], o[i], o[i + 1], o[0]], inside, DARK);
            }
        }
    }
}

/// The ridge it came down on, ploughed up round it: heights along it (x from `CENTRE`, y).
const RIDGE: [(f32, f32); 7] = [(-330.0, 10.0), (-220.0, 48.0), (-90.0, 74.0), (-10.0, 84.0), (75.0, 108.0), (120.0, 74.0), (240.0, 5.0)];

fn ridge(out: &mut Facets) {
    let (cols, rows) = (38, 9);
    let (from, to) = (RIDGE[0].0, RIDGE[RIDGE.len() - 1].0);
    let at = |i: usize, j: usize| {
        let x = from + (to - from) * i as f32 / cols as f32;
        let across = j as f32 / rows as f32 * 2.0 - 1.0;
        let k = RIDGE.windows(2).find(|w| x <= w[1].0).unwrap_or(&RIDGE[RIDGE.len() - 2..]);
        let crest = k[0].1 + (k[1].1 - k[0].1) * (x - k[0].0) / (k[1].0 - k[0].0);
        let bump = |n: u32| hash((i * 41 + j) as u32 * 3 + n + 60_000) - 0.5;
        let y = crest * (1.0 - across.abs().powf(1.7)) * (1.0 + 0.22 * bump(0));
        Vec3::new(CENTRE.x + x + 9.0 * bump(1), y, CENTRE.z + across * 95.0 + 12.0 * bump(2))
    };
    let rock = LinearRgba::from(Color::srgb(0.44, 0.34, 0.34));
    for i in 0..cols {
        for j in 0..rows {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                let n = if n.y < 0.0 { -n } else { n };
                out.tri(t, baked_light(rock, n).mix(&horizon_towards(t[0]), HAZE * 2.0));
            }
        }
    }
}

fn wreck() -> Mesh {
    // The stern half: up in the air, engines to the sky. x runs aft.
    let stern = Transform::from_translation(CENTRE + Vec3::new(18.0, 6.0, 0.0)).with_rotation(Quat::from_rotation_z(0.30) * Quat::from_rotation_x(0.12)).with_scale(Vec3::splat(SCALE));
    let mut h = Hull { out: Facets::default(), place: stern, haze: HAZE };
    h.loft(&[[0.0, 20.0, 0.0, 34.0], [45.0, 25.0, -4.0, 40.0], [105.0, 27.0, -6.0, 44.0], [128.0, 22.0, 0.0, 38.0]], 1);
    // The bridge: a stepped tower with a mast.
    h.cuboid(Vec3::new(88.0, 49.0, 0.0), Vec3::new(20.0, 7.0, 13.0), HULL);
    h.cuboid(Vec3::new(94.0, 61.0, 0.0), Vec3::new(12.0, 6.0, 10.0), HULL * 1.1);
    h.cuboid(Vec3::new(92.0, 70.0, 0.0), Vec3::new(8.0, 3.5, 17.0), HULL);
    h.cuboid(Vec3::new(98.0, 88.0, 0.0), Vec3::new(0.9, 16.0, 0.9), DARK);
    h.cuboid(Vec3::new(98.0, 92.0, 0.0), Vec3::new(5.0, 0.7, 0.7), DARK);
    h.lamp(Vec3::new(98.0, 105.0, 0.0), Vec3::new(1.4, 1.4, 1.4), LinearRgba::rgb(9.0, 0.5, 0.3));
    h.lamp(Vec3::new(92.0, 70.5, 0.0), Vec3::new(7.0, 0.9, 17.2), WINDOW);
    // Fins and engines.
    for side in [-1.0f32, 1.0] {
        h.cuboid(Vec3::new(112.0, 16.0, side * 34.0), Vec3::new(18.0, 2.5, 12.0), HULL * 0.9);
        h.cuboid(Vec3::new(118.0, 20.0, side * 46.0), Vec3::new(16.0, 14.0, 2.2), HULL);
        for y in [9.0, 27.0] {
            h.loft(&[[126.0, 6.0, y - 6.0, y + 6.0], [140.0, 9.0, y - 9.0, y + 9.0]].map(|[x, w, lo, hi]| [x, w, lo, hi]), 700);
        }
    }
    h.cuboid(Vec3::new(116.0, -14.0, 0.0), Vec3::new(14.0, 12.0, 2.2), HULL);
    // Turrets along the spine, dead, one with its guns still up.
    for (x, up) in [(24.0, 0.5f32), (50.0, 0.1)] {
        h.cuboid(Vec3::new(x, 41.0, 0.0), Vec3::new(7.0, 3.5, 7.0), HULL * 0.9);
        for z in [-2.5, 2.5] {
            let tip = Vec3::new(x - 20.0 * up.cos(), 43.0 + 20.0 * up.sin(), z);
            let root = Vec3::new(x, 43.0, z);
            h.quad([root, tip, tip + Vec3::Y * 1.8, root + Vec3::Y * 1.8], root - Vec3::Z * z, DARK);
        }
    }
    // Rows of windows, some out.
    for deck in 0..3 {
        for i in 0..26 {
            if hash(deck * 100 + i) < 0.45 {
                let x = 6.0 + i as f32 * 4.4;
                h.lamp(Vec3::new(x, 14.5 + deck as f32 * 3.4, 0.0), Vec3::new(1.1, 0.5, 26.9), WINDOW);
            }
        }
    }
    // The break: bare ribs, and fire inside.
    let ribs = |h: &mut Hull, sign: f32| {
        for i in 0..4 {
            let x = sign * (4.0 + i as f32 * 5.0);
            let s = 1.0 - i as f32 * 0.13;
            for z in [-1.0f32, 1.0] {
                h.cuboid(Vec3::new(x, 16.0 * s, z * 18.0 * s), Vec3::new(0.8, 15.0 * s, 0.8), DARK);
            }
            h.cuboid(Vec3::new(x, 31.0 * s, 0.0), Vec3::new(0.8, 0.8, 18.0 * s), DARK);
        }
        for (y, z) in [(8.0, 5.0), (14.0, -9.0), (22.0, 6.0)] {
            h.lamp(Vec3::new(sign * 1.5, y, z), Vec3::new(3.0, 2.0, 4.0), FIRE);
        }
    };
    ribs(&mut h, -1.0);
    // The bow half: slumped the other way, its nose in the ground.
    h.place = Transform::from_translation(CENTRE + Vec3::new(-16.0, 4.0, 8.0)).with_rotation(Quat::from_rotation_y(0.16) * Quat::from_rotation_z(0.13) * Quat::from_rotation_x(-0.16))
        .with_scale(Vec3::splat(SCALE));
    h.loft(&[[-150.0, 3.0, 10.0, 16.0], [-120.0, 11.0, 4.0, 24.0], [-60.0, 19.0, 0.0, 32.0], [0.0, 20.0, 0.0, 34.0]], 400);
    ribs(&mut h, 1.0);
    for x in [-38.0, -74.0] {
        h.cuboid(Vec3::new(x, 34.0, 0.0), Vec3::new(8.0, 4.0, 7.0), HULL * 0.9);
    }
    for i in 0..22 {
        if hash(9_000 + i) < 0.3 {
            h.lamp(Vec3::new(-96.0 + i as f32 * 4.4, 17.0, 0.0), Vec3::new(1.1, 0.5, 20.4), WINDOW);
        }
    }
    ridge(&mut h.out);
    h.out.mesh()
}

/// A lump of its smoke: how far through its climb it starts (0..1), and a number of its own (0..1).
#[derive(Component)]
struct Smoke(f32, f32);

const PUFFS: u32 = 34;
/// Seconds from the wreck to the top of the column.
const CLIMB: f32 = 70.0;

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(facet_material());
    commands.spawn((Name::new("Wreck"), Mesh3d(meshes.add(wreck())), MeshMaterial3d(material.clone()), NotShadowCaster, NotShadowReceiver));
    let mut puff = Facets::default();
    let haze = horizon_towards(CENTRE);
    for t in lump(2, 5, -2.0) {
        let n = (t[0] + t[1] + t[2]).normalize_or_zero();
        puff.tri(t, baked_light(LinearRgba::rgb(0.16, 0.13, 0.15), n).mix(&haze, 0.14));
    }
    let puff = meshes.add(puff.mesh());
    for i in 0..PUFFS {
        commands.spawn((
            Name::new("Wreck smoke"),
            Smoke(i as f32 / PUFFS as f32, hash(i + 40)),
            Mesh3d(puff.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_scale(Vec3::ZERO),
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// Up from the break and away on the wind, swelling, then shrinking to nothing at the top.
fn smoke(time: Res<Time>, mut puffs: Query<(&Smoke, &mut Transform)>) {
    for (s, mut t) in &mut puffs {
        let k = (s.0 + time.elapsed_secs() / CLIMB).fract();
        let wobble = s.1 * 2.0 - 1.0;
        let side = (s.1 * 57.0).sin();
        t.translation = CENTRE + Vec3::new(-150.0 * k * k - 20.0 * k + wobble * 34.0 * k, 34.0 + 210.0 * k + side * 16.0 * k, side * 26.0 * k);
        t.scale = Vec3::splat((5.0 + 30.0 * k) * (0.55 + 0.7 * s.1) * (1.0 - ((k - 0.7) / 0.3).max(0.0).powi(2)) * (k * 12.0).min(1.0));
    }
}

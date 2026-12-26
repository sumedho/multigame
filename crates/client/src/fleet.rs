//! A battle between two fleets in the northern sky (cosmetic; where they hang is `Look::fleets`). It follows the round: the fewer tickets left, the
//! heavier the fire; a side that's running out has its flagship burning, and the loser's blows up
//! at the end.

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use shared::conquest::{MatchState, Team};

use crate::clouds::{Facets, facet_material, lump};
use crate::look::look;
use crate::sky::{baked_light, hash, horizon_towards};
use crate::wreck::{DARK, HULL, Hull};

pub struct FleetPlugin;

impl Plugin for FleetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(Update, (fight, fly).chain());
    }
}

/// Two escorts each: offsets from the flagship (x towards the enemy), and size.
const ESCORTS: [(Vec3, f32); 2] = [(Vec3::new(62.0, 38.0, 40.0), 0.34), (Vec3::new(48.0, -40.0, -30.0), 0.42)];

#[derive(Resource)]
struct FleetAssets {
    bolt: Handle<Mesh>,
    ball: Handle<Mesh>,
    smoke: Handle<Mesh>,
    fire: [Handle<StandardMaterial>; 2],
    flash: Handle<StandardMaterial>,
    facets: Handle<StandardMaterial>,
}

/// Something in the air up there, gone after `life` seconds.
#[derive(Component)]
struct Flying {
    age: f32,
    life: f32,
    vel: Vec3,
    /// Full size, and how it changes over its life.
    size: f32,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A shot; when it gets there, a hit or (now and then) a big one.
    Bolt { big: bool },
    Flash,
    Smoke,
}

/// A warship, nose along -x of `place`, with its light baked in for where it hangs.
fn ship(out: Facets, place: Transform, team: Team, seed: u32) -> Facets {
    let mut h = Hull { out, place, haze: 0.42 };
    let glow = LinearRgba::from(team.color());
    h.loft(&[[-78.0, 2.0, -2.0, 4.0], [-52.0, 8.0, -6.0, 8.0], [-8.0, 11.0, -9.0, 11.0], [48.0, 13.0, -10.0, 13.0], [66.0, 9.0, -6.0, 9.0]], seed);
    h.cuboid(Vec3::new(30.0, 18.0, 0.0), Vec3::new(12.0, 6.0, 6.0), HULL);
    h.cuboid(Vec3::new(34.0, 27.0, 0.0), Vec3::new(5.0, 4.0, 9.0), HULL);
    h.cuboid(Vec3::new(20.0, -14.0, 0.0), Vec3::new(20.0, 5.0, 4.0), DARK);
    for z in [-1.0, 1.0] {
        h.cuboid(Vec3::new(44.0, 0.0, z * 18.0), Vec3::new(18.0, 1.6, 9.0), HULL);
        h.cuboid(Vec3::new(50.0, 0.0, z * 27.0), Vec3::new(16.0, 5.0, 3.0), DARK);
    }
    // Its team's lines along the flanks, and the engines.
    h.lamp(Vec3::new(5.0, 2.5, 0.0), Vec3::new(42.0, 0.9, 13.6), glow * 2.2);
    h.lamp(Vec3::new(50.0, 0.0, 0.0), Vec3::new(14.0, 1.0, 30.4), glow * 2.2);
    h.lamp(Vec3::new(68.5, 1.0, 0.0), Vec3::new(3.0, 5.0, 6.0), glow * 5.0);
    h.out
}

/// How ship `i` of a side sits: nose towards the enemy.
fn berth(side: usize, escort: Option<usize>) -> Transform {
    let ships = look().fleets;
    let to = ships[1 - side] - ships[side];
    // -x of the model along `to`.
    let turn = Quat::from_rotation_arc(Vec3::NEG_X, to.normalize());
    let (off, size) = escort.map_or((Vec3::ZERO, 1.0), |i| ESCORTS[i]);
    Transform::from_translation(ships[side] + turn * (off * Vec3::new(-1.0, 1.0, 1.0))).with_rotation(turn).with_scale(Vec3::splat(size))
}

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let facets = materials.add(facet_material());
    for (side, team) in [Team::Cobalt, Team::Ember].into_iter().enumerate() {
        let mut out = Facets::default();
        for escort in [None, Some(0), Some(1)] {
            out = ship(out, berth(side, escort), team, 1_000 + side as u32 * 300 + escort.map_or(0, |e| e as u32 + 1) * 77);
        }
        commands.spawn((Name::new("Fleet"), Mesh3d(meshes.add(out.mesh())), MeshMaterial3d(facets.clone()), NotShadowCaster, NotShadowReceiver));
    }
    let glow = |materials: &mut Assets<StandardMaterial>, c: LinearRgba| {
        materials.add(StandardMaterial { base_color: c.into(), unlit: true, fog_enabled: false, ..default() })
    };
    let mut smoke = Facets::default();
    let haze = horizon_towards(look().fleets[0].lerp(look().fleets[1], 0.5));
    for t in lump(1, 9, -2.0) {
        let n = (t[0] + t[1] + t[2]).normalize_or_zero();
        smoke.tri(t, baked_light(LinearRgba::rgb(0.13, 0.11, 0.13), n).mix(&haze, 0.35));
    }
    commands.insert_resource(FleetAssets {
        bolt: meshes.add(Cuboid::new(0.9, 0.9, 15.0)),
        ball: meshes.add(Sphere::new(1.0).mesh().ico(1).expect("a valid icosphere")),
        smoke: meshes.add(smoke.mesh()),
        fire: [Team::Cobalt, Team::Ember].map(|t| glow(&mut materials, LinearRgba::from(t.color()) * 6.0)),
        flash: glow(&mut materials, LinearRgba::rgb(14.0, 8.0, 3.5)),
        facets,
    });
}

/// How hard they're fighting (0..1), from how few tickets the losing side has left.
fn heat(tickets: [u16; 2], full: u16) -> f32 {
    1.0 - tickets[0].min(tickets[1]) as f32 / full.max(1) as f32
}

#[derive(Default)]
struct Fight {
    next_shot: f32,
    next_smoke: f32,
    count: u32,
    /// The most tickets seen: what the round started with.
    full: u16,
    /// Seconds since the round was won.
    over: f32,
}

fn fight(time: Res<Time>, state: Query<&MatchState>, assets: Res<FleetAssets>, mut f: Local<Fight>, mut commands: Commands) {
    let Some(state) = state.iter().next() else {
        return;
    };
    let dt = time.delta_secs();
    f.full = f.full.max(state.tickets[0]).max(state.tickets[1]);
    f.over = if state.winner.is_some() { f.over + dt } else { 0.0 };
    let heat = heat(state.tickets, f.full);
    f.count = f.count.wrapping_add(1);
    let seed = f.count.wrapping_mul(29);
    let r = |k: u32| hash(seed.wrapping_add(k));
    let scatter = |k: u32| Vec3::new(r(k) - 0.5, r(k + 1) - 0.5, r(k + 2) - 0.5);

    f.next_shot -= dt * (0.7 + 7.0 * heat * heat);
    if f.next_shot <= 0.0 && state.winner.is_none() {
        // (Uneven, so it comes in flurries.)
        f.next_shot = 0.3 + 1.4 * r(0);
        let side = usize::from(r(1) < 0.5);
        let from = berth(side, [None, Some(0), Some(1)][(r(2) * 2.99) as usize]);
        let at = from * Vec3::new(-60.0 + 70.0 * r(3), 8.0, 0.0);
        // Now and then one goes wide.
        let to = berth(1 - side, None) * (scatter(4) * Vec3::new(100.0, 18.0, 14.0)) + scatter(8) * if r(7) < 0.25 { 160.0 } else { 0.0 };
        let (path, speed) = (to - at, 230.0);
        commands.spawn((
            Flying { age: 0.0, life: path.length() / speed, vel: path.normalize() * speed, size: 1.0, kind: Kind::Bolt { big: r(11) < 0.12 + 0.2 * heat } },
            Mesh3d(assets.bolt.clone()),
            MeshMaterial3d(assets.fire[side].clone()),
            Transform::from_translation(at).looking_to(path, Vec3::Y),
            NotShadowCaster,
        ));
    }

    f.next_smoke -= dt;
    if f.next_smoke <= 0.0 {
        f.next_smoke = 0.45;
        for side in 0..2 {
            let lost = state.winner.is_some_and(|w| w.index() != side);
            let left = state.tickets[side] as f32 / f.full.max(1) as f32;
            if left > 0.4 && !lost {
                continue;
            }
            let at = berth(side, None) * Vec3::new(18.0, 10.0, 0.0);
            commands.spawn((
                Flying { age: 0.0, life: 13.0, vel: Vec3::new(-3.0, 6.0, 0.0) + scatter(20) * 3.0, size: 8.0 + 10.0 * (1.0 - left), kind: Kind::Smoke },
                Mesh3d(assets.smoke.clone()),
                MeshMaterial3d(assets.facets.clone()),
                Transform::from_translation(at).with_scale(Vec3::splat(0.01)),
                NotShadowCaster,
            ));
            // Its last moments.
            if lost && f.over < 7.0 {
                let at = berth(side, None) * (scatter(30) * Vec3::new(130.0, 20.0, 16.0));
                burst(&mut commands, &assets, at, 10.0 + 14.0 * r(33));
            }
        }
    }
}

fn burst(commands: &mut Commands, assets: &FleetAssets, at: Vec3, size: f32) {
    commands.spawn((
        Flying { age: 0.0, life: 0.25 + size * 0.03, vel: Vec3::ZERO, size, kind: Kind::Flash },
        Mesh3d(assets.ball.clone()),
        MeshMaterial3d(assets.flash.clone()),
        Transform::from_translation(at).with_scale(Vec3::splat(0.01)),
        NotShadowCaster,
    ));
}

fn fly(time: Res<Time>, assets: Res<FleetAssets>, mut flying: Query<(Entity, &mut Flying, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (e, mut f, mut t) in &mut flying {
        f.age += dt;
        if f.age >= f.life {
            commands.entity(e).despawn();
            if let Kind::Bolt { big } = f.kind {
                burst(&mut commands, &assets, t.translation, if big { 13.0 } else { 3.5 });
            }
            continue;
        }
        t.translation += f.vel * dt;
        let k = f.age / f.life;
        match f.kind {
            Kind::Bolt { .. } => {}
            Kind::Flash => t.scale = Vec3::splat(f.size * (k * 6.0).min(1.0) * (1.0 - k)),
            Kind::Smoke => t.scale = Vec3::splat(f.size * (0.25 + 0.75 * k.sqrt()) * (1.0 - k * k * k)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_heats_up_as_tickets_run_out() {
        assert_eq!(heat([150, 150], 150), 0.0);
        assert!(heat([150, 30], 150) > heat([90, 100], 150));
        assert_eq!(heat([0, 80], 150), 1.0);
        assert!(heat([0, 0], 0).is_finite());
    }

    #[test]
    fn ships_face_each_other() {
        let ships = look().fleets;
        for side in 0..2 {
            let nose = berth(side, None).rotation * Vec3::NEG_X;
            assert!(nose.dot((ships[1 - side] - ships[side]).normalize()) > 0.999);
        }
    }
}

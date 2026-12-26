//! A battle between two fleets in the northern sky (cosmetic; where they hang is `Look::fleets`). It follows the round: the fewer tickets left, the
//! heavier the fire; a side that's running out has its flagship burning; in the last push wreckage
//! streaks down out of the battle; and at the end the loser's flagship breaks its back and falls.

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use shared::conquest::{MatchState, Team};

use crate::clouds::{Facets, facet_material, lump};
use crate::look::look;
use crate::sky::{baked_light, hash, horizon_towards};
use crate::sound::{PlaySfx, Sfx};
use crate::story::Story;
use crate::wreck::{DARK, HULL, Hull};

pub struct FleetPlugin;

impl Plugin for FleetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(Update, (fight, break_up, fly).chain());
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
    flame: Handle<StandardMaterial>,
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
    /// A burning piece of a ship, falling, trailing smoke.
    Wreckage,
}

/// Half a flagship (`side`; its bow or its stern), and where it belongs.
#[derive(Component)]
struct Flagship {
    side: usize,
    bow: bool,
    home: Vec3,
}

/// When (seconds after the round's won) the loser's flagship breaks in two.
pub const BREAKS_AT: f32 = 4.2;
/// Where along its hull (as `ship` builds it).
const BREAK: f32 = -8.0;

/// A warship, nose along -x of `place`, with its light baked in for where it hangs.
fn ship(out: Facets, place: Transform, team: Team, seed: u32) -> Facets {
    stern(bow(out, place, team, seed), place, team, seed + 40)
}

/// Its two halves, which part at `BREAK`.
fn bow(out: Facets, place: Transform, team: Team, seed: u32) -> Facets {
    let mut h = Hull { out, place, haze: 0.42 };
    h.loft(&[[-78.0, 2.0, -2.0, 4.0], [-52.0, 8.0, -6.0, 8.0], [BREAK, 11.0, -9.0, 11.0]], seed);
    h.lamp(Vec3::new(-23.0, 2.5, 0.0), Vec3::new(14.0, 0.9, 13.6), LinearRgba::from(team.color()) * 2.2);
    h.out
}

fn stern(out: Facets, place: Transform, team: Team, seed: u32) -> Facets {
    let mut h = Hull { out, place, haze: 0.42 };
    let glow = LinearRgba::from(team.color());
    h.loft(&[[BREAK, 11.0, -9.0, 11.0], [48.0, 13.0, -10.0, 13.0], [66.0, 9.0, -6.0, 9.0]], seed);
    h.cuboid(Vec3::new(30.0, 18.0, 0.0), Vec3::new(12.0, 6.0, 6.0), HULL);
    h.cuboid(Vec3::new(34.0, 27.0, 0.0), Vec3::new(5.0, 4.0, 9.0), HULL);
    h.cuboid(Vec3::new(20.0, -14.0, 0.0), Vec3::new(20.0, 5.0, 4.0), DARK);
    for z in [-1.0, 1.0] {
        h.cuboid(Vec3::new(44.0, 0.0, z * 18.0), Vec3::new(18.0, 1.6, 9.0), HULL);
        h.cuboid(Vec3::new(50.0, 0.0, z * 27.0), Vec3::new(16.0, 5.0, 3.0), DARK);
    }
    // Its team's lines along the flanks, and the engines.
    h.lamp(Vec3::new(20.0, 2.5, 0.0), Vec3::new(27.0, 0.9, 13.6), glow * 2.2);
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
        let seed = 1_000 + side as u32 * 300;
        for escort in [0, 1] {
            out = ship(out, berth(side, Some(escort)), team, seed + (escort as u32 + 1) * 77);
        }
        commands.spawn((Name::new("Fleet"), Mesh3d(meshes.add(out.mesh())), MeshMaterial3d(facets.clone()), NotShadowCaster, NotShadowReceiver));
        // The flagship is in halves, each about its own middle, so that it can break up.
        for (is_bow, middle) in [(true, -40.0), (false, 28.0)] {
            let place = berth(side, None);
            let home = place * Vec3::new(middle, 0.0, 0.0);
            let build = if is_bow { bow } else { stern };
            let mesh = build(Facets::default(), place, team, seed).mesh().translated_by(-home);
            commands.spawn((
                Name::new("Flagship"),
                Flagship { side, bow: is_bow, home },
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(facets.clone()),
                Transform::from_translation(home),
                NotShadowCaster,
                NotShadowReceiver,
            ));
        }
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
        flame: glow(&mut materials, LinearRgba::rgb(4.5, 1.1, 0.12)),
        facets,
    });
}

/// Where half a flagship has got to, `t` seconds after it broke: its middle, and how it's turned.
fn fallen(home: Vec3, side: usize, bow: bool, t: f32) -> (Vec3, Quat) {
    let along = berth(side, None).rotation * if bow { Vec3::NEG_X } else { Vec3::X };
    let t = t.max(0.0);
    // Slowly at first, as if it can't believe it. The bow drops its nose, the stern its engines.
    let down = 1.0 * t * t + 0.13 * t * t * t;
    let tip = 0.75 * (1.0 - (-0.03 * t * t).exp());
    let axis = along.cross(Vec3::NEG_Y).normalize_or_zero();
    let roll = Quat::from_axis_angle(along, if bow { 0.7 } else { -0.5 } * (1.0 - (-0.02 * t * t).exp()));
    (home + along * 3.5 * t - Vec3::Y * down, Quat::from_axis_angle(axis, tip) * roll)
}

/// The middle of the loser's flagship, `over` seconds after the round was won (for the camera).
pub fn dying_flagship(loser: Team, over: f32) -> Vec3 {
    let side = loser.index();
    let home = berth(side, None) * Vec3::new(BREAK, 0.0, 0.0);
    fallen(home, side, true, over - BREAKS_AT).0.lerp(fallen(home, side, false, over - BREAKS_AT).0, 0.5)
}

#[derive(Default)]
struct Fight {
    next_shot: f32,
    next_smoke: f32,
    next_wreckage: f32,
    count: u32,
}

fn fight(time: Res<Time>, story: Res<Story>, state: Query<&MatchState>, assets: Res<FleetAssets>, mut f: Local<Fight>, mut commands: Commands) {
    let Some(state) = state.iter().next() else {
        return;
    };
    let dt = time.delta_secs();
    let heat = state.tension();
    f.count = f.count.wrapping_add(1);
    let seed = f.count.wrapping_mul(29);
    let r = |k: u32| hash(seed.wrapping_add(k));
    let scatter = |k: u32| Vec3::new(r(k) - 0.5, r(k + 1) - 0.5, r(k + 2) - 0.5);

    f.next_shot -= dt * (0.7 + 7.0 * heat * heat) * if state.last_push() { 1.6 } else { 1.0 };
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

    // The last push: pieces of ships come down, far off to the north.
    f.next_wreckage -= dt;
    if f.next_wreckage <= 0.0 && state.last_push() {
        f.next_wreckage = 1.2 + 2.6 * r(40);
        let at = berth(usize::from(r(41) < 0.5), [None, Some(0), Some(1)][(r(42) * 2.99) as usize]).translation;
        let vel = Vec3::new(70.0 * (r(43) - 0.5), 14.0 * r(44), -10.0 - 25.0 * r(45));
        burst(&mut commands, &assets, at, 11.0);
        wreckage(&mut commands, &assets, at, vel, 2.0 + 2.5 * r(46));
    }

    f.next_smoke -= dt;
    if f.next_smoke <= 0.0 {
        f.next_smoke = 0.45;
        for side in 0..2 {
            let lost = state.winner.is_some_and(|w| w.index() != side);
            let left = state.left(Team::BOTH[side]);
            if (left > 0.4 && !lost) || (lost && story.over > BREAKS_AT) {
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
            if lost {
                let at = berth(side, None) * (scatter(30) * Vec3::new(130.0, 20.0, 16.0));
                burst(&mut commands, &assets, at, 10.0 + 14.0 * r(33));
            }
        }
    }
}

fn wreckage(commands: &mut Commands, assets: &FleetAssets, at: Vec3, vel: Vec3, size: f32) {
    commands.spawn((
        Flying { age: 0.0, life: 14.0, vel, size, kind: Kind::Wreckage },
        Mesh3d(assets.ball.clone()),
        MeshMaterial3d(assets.flame.clone()),
        Transform::from_translation(at).with_scale(Vec3::splat(size)),
        NotShadowCaster,
    ));
}

/// The loser's flagship: blasts run along it, it breaks in two, and the halves go down burning. All
/// from how long the round's been over, so a new round finds it whole again.
fn break_up(
    time: Res<Time>,
    story: Res<Story>,
    assets: Res<FleetAssets>,
    mut halves: Query<(&Flagship, &mut Transform, &mut Visibility)>,
    mut last: Local<f32>,
    mut next: Local<f32>,
    mut count: Local<u32>,
    mut sfx: MessageWriter<PlaySfx>,
    mut commands: Commands,
) {
    let (before, over) = (core::mem::replace(&mut *last, story.over), story.over);
    let Some(loser) = story.loser else {
        for (f, mut t, mut visibility) in &mut halves {
            visibility.set_if_neq(Visibility::Inherited);
            if t.translation != f.home {
                *t = Transform::from_translation(f.home);
            }
        }
        return;
    };
    let crossed = |at: f32| before < at && over >= at && over - before < 1.0;
    *next -= time.delta_secs();
    let puff = *next <= 0.0;
    if puff {
        *next = 0.11;
        *count = count.wrapping_add(1);
    }
    let seed = count.wrapping_mul(37).wrapping_add(90_000);
    let r = |k: u32| hash(seed.wrapping_add(k));
    let scatter = |k: u32| Vec3::new(r(k) - 0.5, r(k + 1) - 0.5, r(k + 2) - 0.5);
    let side = loser.index();
    if crossed(BREAKS_AT) {
        let at = berth(side, None) * Vec3::new(BREAK, 0.0, 0.0);
        burst(&mut commands, &assets, at, 62.0);
        for i in 0..11u32 {
            let dir = Vec3::new(hash(i * 3 + 7) - 0.5, hash(i * 3 + 8) - 0.25, hash(i * 3 + 9) - 0.5).normalize_or_zero();
            burst(&mut commands, &assets, at + dir * 26.0, 16.0 + 14.0 * hash(i + 70));
            wreckage(&mut commands, &assets, at, dir * (28.0 + 30.0 * hash(i + 50)), 2.0 + 3.0 * hash(i + 60));
        }
        // (The mixer holds the boom back until it's had time to get here.)
        sfx.write(PlaySfx::at(Sfx::Thunder, at).speed(0.62).volume(2.0));
    }
    for (f, mut t, mut visibility) in halves.iter_mut().filter(|(f, ..)| f.side == side) {
        let since = over - BREAKS_AT;
        let (at, turn) = fallen(f.home, f.side, f.bow, since);
        *t = Transform::from_translation(at).with_rotation(turn);
        // It comes down on the sea or the hills beyond the map.
        let gone = at.y < LANDS;
        if gone && *visibility != Visibility::Hidden {
            burst(&mut commands, &assets, at.with_y(LANDS), 75.0);
            sfx.write(PlaySfx::at(Sfx::Thunder, at).speed(0.75).volume(1.6));
        }
        visibility.set_if_neq(if gone { Visibility::Hidden } else { Visibility::Inherited });
        if !puff || gone || since < 0.0 {
            continue;
        }
        // Fire and smoke pour out of the broken end.
        let end = at + turn * (berth(f.side, None).rotation * if f.bow { Vec3::X * 30.0 } else { Vec3::NEG_X * 34.0 });
        burst(&mut commands, &assets, end + scatter(1) * 18.0, 6.0 + 9.0 * r(4));
        burst(&mut commands, &assets, at + turn * (berth(f.side, None).rotation * (scatter(20) * Vec3::new(60.0, 16.0, 20.0))), 3.0 + 6.0 * r(24));
        commands.spawn((
            Flying { age: 0.0, life: 4.5, vel: Vec3::Y * 9.0 + scatter(8) * 6.0, size: 6.0 + 6.0 * r(5), kind: Kind::Smoke },
            Mesh3d(assets.smoke.clone()),
            MeshMaterial3d(assets.facets.clone()),
            Transform::from_translation(end + scatter(12) * 12.0).with_scale(Vec3::splat(0.01)),
            NotShadowCaster,
        ));
    }
}

/// How low anything falling out of the battle gets before it's down (m).
const LANDS: f32 = 6.0;

fn burst(commands: &mut Commands, assets: &FleetAssets, at: Vec3, size: f32) {
    // (Some white hot, more of them orange.)
    let hot = size < 5.0 || (at.x * 7.3).rem_euclid(1.0) < 0.35;
    commands.spawn((
        Flying { age: 0.0, life: 0.25 + size * 0.03, vel: Vec3::ZERO, size, kind: Kind::Flash },
        Mesh3d(assets.ball.clone()),
        MeshMaterial3d(if hot { assets.flash.clone() } else { assets.flame.clone() }),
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
            Kind::Wreckage => {
                f.vel.y -= 9.0 * dt;
                // A puff of smoke behind it every so often.
                let every = 0.1;
                if (f.age / every).floor() != ((f.age - dt) / every).floor() {
                    commands.spawn((
                        Flying { age: 0.0, life: 3.2, vel: Vec3::Y * 2.0, size: f.size * 1.3, kind: Kind::Smoke },
                        Mesh3d(assets.smoke.clone()),
                        MeshMaterial3d(assets.facets.clone()),
                        Transform::from_translation(t.translation).with_scale(Vec3::splat(0.01)),
                        NotShadowCaster,
                    ));
                }
                if t.translation.y < LANDS {
                    commands.entity(e).despawn();
                    burst(&mut commands, &assets, t.translation, f.size * 5.0);
                }
            }
            Kind::Flash => t.scale = Vec3::splat(f.size * (k * 6.0).min(1.0) * (1.0 - k)),
            Kind::Smoke => t.scale = Vec3::splat(f.size * (0.25 + 0.75 * k.sqrt()) * (1.0 - k * k * k)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flagship's whole until it breaks, comes apart, and is down before the next round.
    #[test]
    fn the_flagship_falls_in_time() {
        for side in 0..2 {
            let home = look().fleets[side];
            assert_eq!(fallen(home, side, true, -1.0).0, home);
            let at = |bow, t| fallen(home, side, bow, t);
            assert!(at(true, 3.0).0.distance(at(false, 3.0).0) > 15.0, "the halves part");
            let left = shared::conquest::ROUND_RESTART_SECS - BREAKS_AT;
            assert!(at(true, left - 2.0).0.y < LANDS && at(false, left - 2.0).0.y < LANDS);
            // Neither half turns end over end.
            assert!(at(true, left).1.angle_between(Quat::IDENTITY) < 1.6);
        }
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

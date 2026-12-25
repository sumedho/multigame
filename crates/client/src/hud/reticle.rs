//! Curved gauges hugging the crosshair, for the things you need mid-fight without looking away:
//!
//! - left: your gun's readiness. On foot, the reload; driving, the tank cannon's reload (red when
//!   out of shells) or the autocannon's heat (cyan to amber to red, flashing when it's locked).
//! - right: your vehicle's hull, while you're in one.
//!
//! Each gauge is a round node whose border is drawn with a conic gradient: a hard-edged fill over a
//! dim track, over part of the circle.
//!
//! Aiming the grenade launcher also shows its sight's range ladder: a mark below the crosshair for
//! each of `GRENADE_SIGHT_RANGES`. Put the mark for the target's range on the target and the
//! grenade lands there (on the level; aim a little higher for a target above you). No arc is
//! drawn: judging the range is the skill.

use super::style::*;
use crate::player::LocalPlayer;
use bevy::prelude::*;
use bevy::ui::{AngularColorStop, ConicGradient, UiPosition};
use core::f32::consts::TAU;
use shared::protocol::*;
use shared::vehicle::{HEAT_MAX, Seat, Seated, Vehicle, VehicleHealth, VehicleWeapon};

const SIZE: f32 = 84.0;
const THICKNESS: f32 = 3.0;
/// Each arc covers this much of the circle, centred on the left or right.
const SPAN: f32 = 0.36 * TAU;

/// Where a fixed gun (the Wasp's) is pointing: a small ring over that spot, which lags the
/// crosshair as the bike comes round.
#[derive(Component)]
struct GunPip;

/// One mark of the grenade launcher's range ladder (an index into `GRENADE_SIGHT_RANGES`).
#[derive(Component)]
struct RangeMark(usize);

#[derive(Component, Clone, Copy, PartialEq)]
enum Arc {
    Left,
    Right,
}

pub fn spawn(commands: &mut Commands) {
    for (i, range) in shared::weapon::GRENADE_SIGHT_RANGES.iter().enumerate() {
        // Longer marks for the round 50s, like a real ladder.
        let width = if i % 2 == 1 { 30.0 } else { 18.0 };
        commands
            .spawn((
                RangeMark(i),
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: percent(50),
                    width: px(width),
                    height: px(2),
                    margin: UiRect { left: px(-width / 2.0), ..default() },
                    ..default()
                },
                BackgroundColor(WARN.with_alpha(0.85)),
                Visibility::Hidden,
            ))
            .with_child((
                Text::new(format!("{range:.0}")),
                font(12.0),
                TextColor(WARN.with_alpha(0.85)),
                shadow(),
                Node { position_type: PositionType::Absolute, left: px(width + 5.0), top: px(-8), ..default() },
            ));
    }
    commands.spawn((
        GunPip,
        Node {
            position_type: PositionType::Absolute,
            width: px(16),
            height: px(16),
            margin: UiRect { left: px(-8), top: px(-8), ..default() },
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BorderColor::all(WARN),
        Visibility::Hidden,
    ));
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|root| {
            for arc in [Arc::Left, Arc::Right] {
                root.spawn((
                    arc,
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(SIZE),
                        height: px(SIZE),
                        border: UiRect::all(px(THICKNESS)),
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                    BorderGradient::default(),
                    Visibility::Hidden,
                ));
            }
        });
}

pub struct ReticlePlugin;

impl Plugin for ReticlePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_arcs, place_range_marks).run_if(in_state(crate::GameState::Playing)))
            .add_systems(PostUpdate, place_gun_pip.after(TransformSystems::Propagate).run_if(in_state(crate::GameState::Playing)));
    }
}

/// The grenade launcher's range ladder, while aiming it: each mark the angle below the line of
/// sight that the barrel has to be raised by to land a grenade at that range, as it falls on the
/// screen at the current zoom.
fn place_range_marks(
    local: Query<(&Weapon, &Health, Option<&Seated>), With<LocalPlayer>>,
    aim: Res<crate::player::Aim>,
    camera: Query<&Projection, With<crate::player::FpsCamera>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    mut marks: Query<(&RangeMark, &mut Node, &mut Visibility)>,
) {
    use shared::weapon::{GRENADE_GRAVITY, GRENADE_SIGHT_RANGES, GRENADE_SPEED, WeaponKind, lob_angle};
    let shown = local
        .single()
        .is_ok_and(|(w, h, seated)| w.kind == WeaponKind::GrenadeLauncher && h.is_alive() && seated.is_none() && aim.0 > 0.6);
    let fov = match camera.single() {
        Ok(Projection::Perspective(p)) => p.fov,
        _ => return,
    };
    let half_height = window.single().map_or(360.0, |w| w.height()) / ui_scale.0 / 2.0;
    for (mark, mut node, mut vis) in &mut marks {
        let angle = lob_angle(GRENADE_SIGHT_RANGES[mark.0], GRENADE_SPEED, GRENADE_GRAVITY);
        match angle.filter(|_| shown) {
            Some(a) => {
                let below = a.tan() / (fov / 2.0).tan() * half_height;
                node.margin.top = px(below - 1.0);
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

/// An arc on one side filled to `value` (0..1) from the bottom up, in `color`, over a dim track.
fn arc_gradient(side: Arc, value: f32, color: Color) -> ConicGradient {
    // Angles run clockwise from the top. The left arc runs up from the bottom-left; the right arc
    // runs up from the bottom-right (so it's mirrored: the fill sits at its far end).
    let clear = Color::NONE;
    let track = TRACK.with_alpha(0.32);
    let v = value.clamp(0.0, 1.0);
    let (start, end) = match side {
        Arc::Left => (TAU * 0.5 + (TAU * 0.5 - SPAN) / 2.0, TAU - (TAU * 0.5 - SPAN) / 2.0),
        Arc::Right => ((TAU * 0.5 - SPAN) / 2.0, TAU * 0.5 - (TAU * 0.5 - SPAN) / 2.0),
    };
    let stops = match side {
        // Fill from `start` (bottom-left) towards `end` (top-left).
        Arc::Left => {
            let m = start + SPAN * v;
            vec![
                AngularColorStop::new(clear, 0.0),
                AngularColorStop::new(clear, start),
                AngularColorStop::new(color, start),
                AngularColorStop::new(color, m),
                AngularColorStop::new(track, m),
                AngularColorStop::new(track, end),
                AngularColorStop::new(clear, end),
                AngularColorStop::new(clear, TAU),
            ]
        }
        // Fill from `end` (bottom-right) back towards `start` (top-right).
        Arc::Right => {
            let m = end - SPAN * v;
            vec![
                AngularColorStop::new(clear, 0.0),
                AngularColorStop::new(clear, start),
                AngularColorStop::new(track, start),
                AngularColorStop::new(track, m),
                AngularColorStop::new(color, m),
                AngularColorStop::new(color, end),
                AngularColorStop::new(clear, end),
                AngularColorStop::new(clear, TAU),
            ]
        }
    };
    ConicGradient::new(UiPosition::CENTER, stops)
}

fn update_arcs(
    local: Query<(&Weapon, &Health, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<(&Vehicle, &VehicleHealth, &VehicleWeapon)>,
    time: Res<Time>,
    aim: Res<crate::player::Aim>,
    sight: Res<crate::player::GunSight>,
    mut arcs: Query<(&Arc, &mut BorderGradient, &mut Visibility)>,
) {
    // The gunship's sight shows the gun's state itself.
    let gunsight = sight.0 && aim.0 > 0.6;
    let Ok((weapon, health, seated)) = local.single() else {
        return;
    };
    let vehicle = seated.and_then(|s| vehicles.get(s.vehicle).ok().map(|v| (s.seat, v)));
    let flash = (time.elapsed_secs() * 10.0).sin() > 0.0;
    for (arc, mut gradient, mut vis) in &mut arcs {
        let shown: Option<(f32, Color)> = if !health.is_alive() || gunsight {
            None
        } else {
            match (*arc, vehicle) {
                // Driving: the vehicle's gun.
                (Arc::Left, Some((Seat::Driver, (kind, _, gun)))) => shared::vehicle::active_gun(*kind, gun).map(|spec| {
                    if spec.heat_per_shot > 0 {
                        let heat = gun.heat as f32 / HEAT_MAX as f32;
                        let color = if gun.overheated {
                            if flash { DANGER } else { DANGER.with_alpha(0.35) }
                        } else if heat > 0.7 {
                            mix(WARN, DANGER, (heat - 0.7) / 0.3)
                        } else {
                            mix(ACCENT, WARN, heat / 0.7)
                        };
                        (heat, color)
                    } else if spec.magazine > 0 && gun.ammo == 0 {
                        (1.0, DANGER.with_alpha(0.5))
                    } else {
                        let ready = 1.0 - gun.cooldown as f32 / spec.interval as f32;
                        (ready, if gun.cooldown == 0 { ACCENT } else { WARN })
                    }
                }),
                // On foot (or a gunner): the reload.
                (Arc::Left, _) if weapon.is_reloading() => {
                    let spec = weapon.kind.spec();
                    Some((1.0 - weapon.reload as f32 / spec.reload_ticks as f32, ACCENT))
                }
                (Arc::Right, Some((_, (kind, hull, _)))) => {
                    let f = hull.0 as f32 / kind.max_health() as f32;
                    Some((f, if f < 0.3 { DANGER } else if f < 0.6 { WARN } else { ACCENT }))
                }
                _ => None,
            }
        };
        match shown {
            Some((value, color)) => {
                gradient.0 = vec![arc_gradient(*arc, value, color).into()];
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

/// Driving something with a gun: show where its rounds will actually land, by tracing the shot
/// the way the server will: from the gun (not your eye), along the gun's real aim (the Wasp's nose;
/// the gunship's and tank's limited pitch), dropping as it goes, to the first thing it hits (or as
/// far as it flies, if it hits nothing). The shot doesn't come from your viewpoint, so this is often
/// a little off the crosshair, and a lot off it when the gun can't point where you're looking.
fn place_gun_pip(
    local: Query<&Seated, With<LocalPlayer>>,
    vehicles: Query<(&Vehicle, &avian3d::prelude::Position, &avian3d::prelude::Rotation, &VehicleWeapon)>,
    camera: Query<(&Camera, &GlobalTransform), With<crate::player::FpsCamera>>,
    look: Res<crate::player::LocalLook>,
    rubble: Query<&shared::level::Rubble>,
    scale: Res<UiScale>,
    mut pip: Single<(&mut Node, &mut Visibility), With<GunPip>>,
) {
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let aim = local.single().ok().filter(|s| s.seat == Seat::Driver).and_then(|s| vehicles.get(s.vehicle).ok()).and_then(|(kind, pos, rot, weapon)| {
        // The gun that's selected (the tank's machine gun or its cannon).
        let gun = shared::vehicle::active_gun(*kind, weapon)?;
        // (Where the gun is pointing now: a turret trails the view.)
        let _ = &look;
        let (shot, at, vel) = shared::vehicle::gun_shot(&gun, pos.0, rot.0, &shared::vehicle::turret_look(weapon));
        let spec = shot.spec();
        // Where it comes down; if it'd still be in the air when it's gone, where it is then.
        let landing = shared::weapon::trace_shot(at, vel, spec.gravity, spec.lifetime_ticks, rubble).unwrap_or_else(|| {
            let (mut at, mut vel) = (at, vel);
            for _ in 0..spec.lifetime_ticks {
                shared::weapon::step_projectile(&mut at, &mut vel, spec.gravity, shared::movement::DT);
            }
            at
        });
        let (camera, cam_tf) = camera.single().ok()?;
        camera.world_to_viewport(cam_tf, landing).ok()
    });
    let (node, vis) = &mut *pip;
    match aim {
        Some(at) => {
            node.left = px(at.x / scale.0);
            node.top = px(at.y / scale.0);
            vis.set_if_neq(Visibility::Inherited);
        }
        None => {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

//! The gunship's sight (right mouse while flying one): the view from the nose sensor at 2x,
//! drawn like an attack helicopter's targeting display. A green wash over the picture, and green
//! symbology: a gun cross in the middle, the corners of the field of view, a heading tape along
//! the top, airspeed and radar altitude either side, the range to what's under the cross (a laser
//! rangefinder), the gun's state, and a horizon line.

use super::style::*;
use crate::player::{Aim, FpsCamera, GunSight, LocalLook, LocalPlayer};
use bevy::prelude::*;
use shared::vehicle::{HEAT_MAX, MissileRack, Seat, Seated, VehicleWeapon};

/// The symbology's colour.
const GREEN: Color = Color::srgb(0.45, 1.0, 0.5);
const GREEN_DIM: Color = Color::srgba(0.45, 1.0, 0.5, 0.55);
/// The heading tape: degrees each side of the centre, and pixels per degree.
const TAPE_SPAN: i32 = 30;
const TAPE_PX: f32 = 6.0;
const TAPE_TICKS: usize = (2 * TAPE_SPAN / 5 + 1) as usize;
/// How far the rangefinder reaches (m).
const RANGE_MAX: f32 = 1500.0;

#[derive(Component)]
struct Gunsight;

#[derive(Component)]
struct Wash;

#[derive(Component)]
struct HeadingTick(usize);

#[derive(Component)]
struct HeadingLabel(usize);

#[derive(Component, Clone, Copy)]
enum Readout {
    Heading,
    Speed,
    Altitude,
    Range,
    Gun,
}

#[derive(Component)]
struct Horizon;

pub struct GunsightPlugin;

impl Plugin for GunsightPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update_gunsight.run_if(in_state(crate::GameState::Playing)));
    }
}

fn line(w: f32, h: f32) -> (Node, BackgroundColor) {
    (Node { position_type: PositionType::Absolute, width: px(w), height: px(h), ..default() }, BackgroundColor(GREEN))
}

fn text(readout: Readout, size: f32) -> impl Bundle {
    (readout, Text::new(""), bold(size), TextColor(GREEN), shadow())
}

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn((
            Gunsight,
            Wash,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::NONE),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            // The horizon: two bars either side of the middle, moved up and down to where the
            // horizon is.
            root.spawn((
                Horizon,
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: px(2),
                    justify_content: JustifyContent::Center,
                    column_gap: px(150),
                    ..default()
                },
            ))
            .with_children(|h| {
                for _ in 0..2 {
                    h.spawn((Node { width: px(90), height: px(2), ..default() }, BackgroundColor(GREEN_DIM)));
                }
            });

            // The gun cross: four arms with a gap in the middle, and a dot.
            root.spawn(Node { position_type: PositionType::Absolute, width: px(0), height: px(0), ..default() })
                .with_children(|c| {
                    let (gap, arm, w) = (12.0, 34.0, 2.0);
                    for (x, y, lw, lh) in [
                        (-gap - arm, -w / 2.0, arm, w),
                        (gap, -w / 2.0, arm, w),
                        (-w / 2.0, -gap - arm, w, arm),
                        (-w / 2.0, gap, w, arm),
                        (-1.5, -1.5, 3.0, 3.0),
                    ] {
                        let (mut node, color) = line(lw, lh);
                        node.left = px(x);
                        node.top = px(y);
                        c.spawn((node, color));
                    }
                });

            // The field of view's corners.
            // (Darker outside it, like the edge of a display.)
            root.spawn((
                Node { position_type: PositionType::Absolute, width: vh(84), height: vh(58), ..default() },
                Outline::new(px(4000), px(0), Color::srgba(0.0, 0.04, 0.01, 0.38)),
            ))
            .with_children(|frame| {
                let (len, w) = (36.0, 2.0);
                for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
                    let side = |node: &mut Node| {
                        if right {
                            node.right = px(0);
                        } else {
                            node.left = px(0);
                        }
                        if bottom {
                            node.bottom = px(0);
                        } else {
                            node.top = px(0);
                        }
                    };
                    let (mut across, color) = line(len, w);
                    side(&mut across);
                    frame.spawn((across, color));
                    let (mut down, color) = line(w, len);
                    side(&mut down);
                    frame.spawn((down, color));
                }

                // Labels inside the corners.
                frame.spawn((
                    Node { position_type: PositionType::Absolute, left: px(14), top: px(10), ..default() },
                    Text::new("TADS  TV  2.0X"),
                    bold(15.0),
                    TextColor(GREEN),
                    shadow(),
                ));
                frame.spawn((Node { position_type: PositionType::Absolute, right: px(14), top: px(10), ..default() }, text(Readout::Gun, 15.0)));
                frame.spawn((Node { position_type: PositionType::Absolute, left: px(14), bottom: px(10), ..default() }, text(Readout::Range, 18.0)));

                // Airspeed on the left, altitude on the right, level with the cross.
                frame.spawn((
                    Node { position_type: PositionType::Absolute, left: px(14), top: percent(50), margin: UiRect::top(px(-12)), ..default() },
                    text(Readout::Speed, 20.0),
                ));
                frame.spawn((
                    Node { position_type: PositionType::Absolute, right: px(14), top: percent(50), margin: UiRect::top(px(-12)), ..default() },
                    text(Readout::Altitude, 20.0),
                ));

                // The heading tape, above the frame: ticks every 5 degrees, numbered every 10
                // (in tens of degrees, N/E/S/W at the cardinals), with a caret and the heading.
                let tape_w = 2.0 * TAPE_SPAN as f32 * TAPE_PX;
                frame
                    .spawn(Node {
                        position_type: PositionType::Absolute,
                        top: px(-58),
                        left: percent(50),
                        margin: UiRect::left(px(-tape_w / 2.0)),
                        width: px(tape_w),
                        height: px(30),
                        overflow: Overflow::clip(),
                        ..default()
                    })
                    .with_children(|tape| {
                        for i in 0..TAPE_TICKS {
                            let (mut tick, color) = line(2.0, 8.0);
                            tick.bottom = px(0);
                            tape.spawn((HeadingTick(i), tick, color));
                            tape.spawn((
                                HeadingLabel(i),
                                Node { position_type: PositionType::Absolute, top: px(0), width: px(30), margin: UiRect::left(px(-14)), ..default() },
                                Text::new(""),
                                bold(14.0),
                                TextColor(GREEN),
                                TextLayout::justify(Justify::Center),
                                shadow(),
                            ));
                        }
                    });
                let (mut caret, color) = line(2.0, 10.0);
                caret.top = px(-26);
                caret.left = percent(50);
                caret.margin = UiRect::left(px(-1));
                frame.spawn((caret, color));
                frame.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(-14),
                        left: percent(50),
                        width: px(60),
                        margin: UiRect::left(px(-30)),
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    children![(text(Readout::Heading, 16.0), TextLayout::justify(Justify::Center))],
                ));
            });
        });
}

/// Show the sight once the camera is most of the way to the sensor, and fill it in.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_gunsight(
    aim: Res<Aim>,
    sight: Res<GunSight>,
    look: Res<LocalLook>,
    local: Query<&Seated, With<LocalPlayer>>,
    vehicles: Query<(&avian3d::prelude::Position, &avian3d::prelude::LinearVelocity, &VehicleWeapon, Option<&MissileRack>)>,
    camera: Query<(&Camera, &GlobalTransform), With<FpsCamera>>,
    rubble: Query<&shared::level::Rubble>,
    scale: Res<UiScale>,
    time: Res<Time>,
    mut root: Single<(&mut Visibility, &mut BackgroundColor), With<Wash>>,
    mut nodes: ParamSet<(Query<(&HeadingTick, &mut Node)>, Query<(&HeadingLabel, &mut Node, &mut Text)>, Single<&mut Node, With<Horizon>>)>,
    mut readouts: Query<(&Readout, &mut Text, &mut TextColor), Without<HeadingLabel>>,
) {
    let (vis, wash) = &mut *root;
    let vehicle = local.single().ok().and_then(|s| vehicles.get(s.vehicle).ok());
    // The gunner's readout is the missiles, not the pilot's gun.
    let gunner = local.single().is_ok_and(|s| s.seat == Seat::Weapons);
    let shown = sight.0 && aim.0 > 0.6;
    let (Some((pos, vel, gun, rack)), true, Ok((cam, cam_tf))) = (vehicle, shown, camera.single()) else {
        vis.set_if_neq(Visibility::Hidden);
        return;
    };
    vis.set_if_neq(Visibility::Inherited);
    // A green wash, as from a TV sensor; fades in with the zoom.
    wash.0 = Color::srgba(0.1, 0.45, 0.18, 0.3 * ((aim.0 - 0.6) / 0.4).clamp(0.0, 1.0));

    // Heading: 0 is north (-Z), 90 east (+X).
    let heading = (-look.0.yaw.to_degrees()).rem_euclid(360.0);
    let base = (heading / 5.0).floor() as i32 * 5 - TAPE_SPAN;
    let tick_at = |i: usize| {
        let deg = base + i as i32 * 5;
        (deg, TAPE_SPAN as f32 * TAPE_PX + (deg as f32 - heading) * TAPE_PX)
    };
    for (tick, mut node) in &mut nodes.p0() {
        let (deg, x) = tick_at(tick.0);
        node.left = px(x - 1.0);
        node.height = px(if deg % 10 == 0 { 9.0 } else { 5.0 });
    }
    for (label, mut node, mut text) in &mut nodes.p1() {
        let (deg, x) = tick_at(label.0);
        node.left = px(x);
        let d = deg.rem_euclid(360);
        // (None at the very ends, where they'd be cut in half.)
        let room = x > 12.0 && x < 2.0 * TAPE_SPAN as f32 * TAPE_PX - 12.0;
        let s = match d {
            _ if !room => String::new(),
            0 => "N".to_string(),
            90 => "E".to_string(),
            180 => "S".to_string(),
            270 => "W".to_string(),
            _ if d % 10 == 0 => format!("{}", d / 10),
            _ => String::new(),
        };
        if text.0 != s {
            text.0 = s;
        }
    }

    // The horizon, where the level line ahead of the camera shows on screen.
    let ahead = cam_tf.forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
    if let Ok(at) = cam.world_to_viewport(cam_tf, cam_tf.translation() + ahead * 1000.0) {
        nodes.p2().top = px(at.y / scale.0 - 1.0);
    }

    // The rangefinder: along the line of sight to the ground or a building.
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let from = cam_tf.translation();
    let range = shared::weapon::level_hit(from, from + cam_tf.forward() * RANGE_MAX, rubble).map(|t| t * RANGE_MAX);

    let flash = (time.elapsed_secs() * 6.0).sin() > 0.0;
    let altitude = pos.0.y - shared::terrain::height_at(pos.0);
    for (readout, mut text, mut color) in &mut readouts {
        let mut c = GREEN;
        let s = match readout {
            Readout::Heading => format!("{:03.0}", heading.round() % 360.0),
            Readout::Speed => format!("{:.0} KMH", vel.0.length() * 3.6),
            Readout::Altitude => format!("{:.0} R", altitude.max(0.0)),
            Readout::Range => match range {
                Some(r) => format!("RNG {:04.0}", r),
                None => "RNG ----".into(),
            },
            Readout::Gun if gunner => match rack {
                Some(r) if r.ammo == 0 => {
                    c = DANGER;
                    "MSL  EMPTY".into()
                }
                Some(r) if r.cooldown > 0 => {
                    c = WARN;
                    format!("MSL  {}", r.ammo)
                }
                Some(r) => format!("MSL  {} RDY", r.ammo),
                None => String::new(),
            },
            Readout::Gun => {
                let heat = gun.heat as f32 / HEAT_MAX as f32;
                if gun.overheated {
                    c = if flash { DANGER } else { DANGER.with_alpha(0.4) };
                    "GUN  OVERHEAT".into()
                } else if heat > 0.7 {
                    c = WARN;
                    format!("GUN  HOT {:.0}%", heat * 100.0)
                } else if heat > 0.05 {
                    format!("GUN  HEAT {:.0}%", heat * 100.0)
                } else {
                    "GUN  RDY".into()
                }
            }
        };
        if text.0 != s {
            text.0 = s;
        }
        color.0 = c;
    }
}

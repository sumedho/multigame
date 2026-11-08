//! Objective markers in the world: a small diamond over each control point with its letter and
//! how far away it is, in its owner's colour (blinking when it's fought over). They fade out as
//! you get close (you can see the flag by then) and hide while it's behind you.

use super::style::*;
use crate::player::{FpsCamera, LocalPlayer};
use bevy::prelude::*;
use shared::conquest::{ControlPoint, POINT_COUNT, PointState, points};
use shared::protocol::*;

#[derive(Component)]
struct Marker(usize);
#[derive(Component)]
struct MarkerDiamond(usize);
#[derive(Component)]
struct MarkerText(usize);

const NEUTRAL: Color = Color::srgb(0.85, 0.87, 0.9);

pub fn spawn(commands: &mut Commands) {
    for i in 0..POINT_COUNT {
        commands
            .spawn((
                Marker(i),
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    width: px(60),
                    margin: UiRect::left(px(-30)),
                    ..default()
                },
                Visibility::Hidden,
            ))
            .with_children(|m| {
                m.spawn((
                    MarkerDiamond(i),
                    Node {
                        width: px(16),
                        height: px(16),
                        border: UiRect::all(px(2)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    UiTransform { rotation: Rot2::degrees(45.0), ..default() },
                    BorderColor::all(NEUTRAL),
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                ));
                m.spawn((
                    MarkerText(i),
                    Text::new(""),
                    bold(14.0),
                    TextColor(NEUTRAL),
                    shadow(),
                    TextLayout::justify(bevy::text::Justify::Center),
                    Node { margin: UiRect::top(px(4)), ..default() },
                ));
            });
    }
}

pub struct MarkersPlugin;

impl Plugin for MarkersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, place_markers.after(TransformSystems::Propagate).run_if(in_state(crate::GameState::Playing)));
    }
}

fn place_markers(
    camera: Query<(&Camera, &GlobalTransform), With<FpsCamera>>,
    local: Query<(&Position, &Health), With<LocalPlayer>>,
    cps: Query<(&ControlPoint, &PointState)>,
    scale: Res<UiScale>,
    time: Res<Time>,
    mut markers: Query<(&Marker, &mut Node, &mut Visibility)>,
    mut diamonds: Query<(&MarkerDiamond, &mut BorderColor, &mut BackgroundColor)>,
    mut texts: Query<(&MarkerText, &mut Text, &mut TextColor)>,
) {
    let (Ok((camera, cam_tf)), Ok((me, health))) = (camera.single(), local.single()) else {
        return;
    };
    let mut states = [None; POINT_COUNT];
    for (cp, st) in &cps {
        states[cp.0 as usize] = Some(*st);
    }
    let blink = (time.elapsed_secs() * 6.0).sin() > 0.0;
    let defs = points();
    // (screen position, opacity) for each point, if it's in front of us.
    let mut placed = [None; POINT_COUNT];
    for (i, def) in defs.iter().enumerate() {
        let top = def.pos + Vec3::Y * (def.flag_height + 7.5);
        let dist = (def.pos - me.0).with_y(0.0).length();
        // Fade out within 1.5 radii (you're there), fully shown beyond 3.
        let alpha = ((dist / def.radius - 1.5) / 1.5).clamp(0.0, 1.0);
        if !health.is_alive() || alpha <= 0.0 {
            continue;
        }
        if let Ok(at) = camera.world_to_viewport(cam_tf, top) {
            placed[i] = Some((at / scale.0, alpha, dist));
        }
    }
    for (m, mut node, mut vis) in &mut markers {
        match placed[m.0] {
            Some((at, ..)) => {
                node.left = px(at.x);
                node.top = px(at.y - 10.0);
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
    let color = |i: usize| {
        let st = states[i];
        let owner = st.and_then(|s| s.owner).map_or(NEUTRAL, |t| t.color());
        let fought = st.is_some_and(|s| s.contested || s.attacked);
        if fought && blink { WARN } else { owner }
    };
    for (d, mut border, mut bg) in &mut diamonds {
        let Some((_, alpha, _)) = placed[d.0] else {
            continue;
        };
        let c = color(d.0);
        *border = BorderColor::all(c.with_alpha(alpha));
        bg.0 = c.with_alpha(0.35 * alpha);
    }
    for (t, mut text, mut tc) in &mut texts {
        let Some((_, alpha, dist)) = placed[t.0] else {
            continue;
        };
        text.0 = format!("{}  {:.0}m", defs[t.0].name, dist);
        tc.0 = TEXT.with_alpha(alpha);
    }
}

//! Top centre: each team's tickets as a bar draining towards the middle, a badge per control
//! point (its owner's colour, filling with whoever is ahead on it, blinking when it's fought
//! over), your kills and deaths, and, while you're on a point, a capture chip with its progress.

use super::style::*;
use crate::player::LocalPlayer;
use bevy::prelude::*;
use shared::conquest::{ControlPoint, MatchState, POINT_COUNT, PointState, Team, in_zone, points};
use shared::protocol::*;

const TICKET_BAR: f32 = 200.0;
const NEUTRAL: Color = Color::srgb(0.75, 0.78, 0.8);

#[derive(Component)]
struct TicketText(Team);
#[derive(Component)]
struct TicketFill(Team);
#[derive(Component)]
struct Badge(usize);
#[derive(Component)]
struct BadgeFill(usize);
#[derive(Component)]
pub struct ScoreText;
#[derive(Component)]
struct CaptureChip;
#[derive(Component)]
struct CaptureLabel;
#[derive(Component)]
struct CaptureFill;

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(10),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(5),
            ..default()
        })
        .with_children(|col| {
            col.spawn((
                Node { column_gap: px(10), align_items: AlignItems::Center, padding: UiRect::axes(px(10), px(6)), border_radius: BorderRadius::all(px(4)), ..default() },
                BackgroundColor(PLATE),
            ))
            .with_children(|bar| {
                ticket_side(bar, Team::Cobalt);
                bar.spawn(Node { column_gap: px(5), ..default() }).with_children(|badges| {
                    for i in 0..POINT_COUNT {
                        badges
                            .spawn((
                                Badge(i),
                                Node {
                                    width: px(30),
                                    height: px(30),
                                    border: UiRect::all(px(2)),
                                    border_radius: BorderRadius::all(px(4)),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    overflow: Overflow::clip(),
                                    ..default()
                                },
                                BorderColor::all(NEUTRAL),
                                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.3)),
                            ))
                            .with_children(|b| {
                                b.spawn((
                                    BadgeFill(i),
                                    Node { position_type: PositionType::Absolute, bottom: px(0), left: px(0), width: percent(100), height: percent(0), ..default() },
                                    BackgroundColor(Color::NONE),
                                ));
                                b.spawn((Text::new(points()[i].name.to_string()), bold(18.0), TextColor(TEXT), shadow()));
                            });
                    }
                });
                ticket_side(bar, Team::Ember);
            });
            col.spawn((ScoreText, Text::new(""), light(14.0), TextColor(MUTED), shadow()));
            col.spawn((
                CaptureChip,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(4),
                    padding: UiRect::axes(px(12), px(6)),
                    border_radius: BorderRadius::all(px(4)),
                    margin: UiRect::top(px(4)),
                    ..default()
                },
                BackgroundColor(PLATE),
                Visibility::Hidden,
            ))
            .with_children(|c| {
                c.spawn((CaptureLabel, Text::new(""), bold(17.0), TextColor(TEXT), shadow()));
                bar(c, px(180), 5.0, ACCENT, CaptureFill);
            });
        });
}

/// "COBALT 180 [=====]" (Ember's mirrored), the bar draining towards the badges.
fn ticket_side(parent: &mut ChildSpawnerCommands, team: Team) {
    parent
        .spawn(Node {
            column_gap: px(8),
            align_items: AlignItems::Center,
            flex_direction: if team == Team::Cobalt { FlexDirection::Row } else { FlexDirection::RowReverse },
            ..default()
        })
        .with_children(|side| {
            side.spawn(Node { flex_direction: FlexDirection::Column, align_items: if team == Team::Cobalt { AlignItems::End } else { AlignItems::Start }, ..default() })
                .with_children(|t| {
                    t.spawn((Text::new(team.name().to_uppercase()), bold(13.0), TextColor(team.color())));
                    t.spawn((TicketText(team), Text::new(""), bold(24.0), TextColor(TEXT), shadow()));
                });
            side.spawn((
                Node {
                    width: px(TICKET_BAR),
                    height: px(8),
                    justify_content: if team == Team::Cobalt { JustifyContent::End } else { JustifyContent::Start },
                    border_radius: BorderRadius::all(px(2)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(TRACK),
            ))
            .with_child((TicketFill(team), Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(team.color())));
        });
}

pub struct ConquestHudPlugin;

impl Plugin for ConquestHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_tickets, update_badges, update_score, update_capture).run_if(in_state(crate::GameState::Playing)));
    }
}

fn update_tickets(
    matches: Query<&MatchState>,
    mut most: Local<[u16; 2]>,
    mut texts: Query<(&TicketText, &mut Text, &mut TextColor)>,
    mut fills: Query<(&TicketFill, &mut Node)>,
) {
    let Ok(m) = matches.single() else {
        return;
    };
    // The bars are relative to the most tickets seen (what a round starts with).
    for i in 0..2 {
        most[i] = most[i].max(m.tickets[i]).max(1);
    }
    for (t, mut text, mut color) in &mut texts {
        let n = m.tickets[t.0.index()];
        text.0 = format!("{n}");
        color.0 = if n <= most[t.0.index()] / 6 { DANGER } else { TEXT };
    }
    for (t, mut node) in &mut fills {
        node.width = percent(100.0 * m.tickets[t.0.index()] as f32 / most[t.0.index()] as f32);
    }
}

fn update_badges(
    cps: Query<(&ControlPoint, &PointState)>,
    time: Res<Time>,
    mut badges: Query<(&Badge, &mut BorderColor)>,
    mut fills: Query<(&BadgeFill, &mut Node, &mut BackgroundColor)>,
) {
    let mut states = [None; POINT_COUNT];
    for (cp, st) in &cps {
        states[cp.0 as usize] = Some(*st);
    }
    let blink = (time.elapsed_secs() * 6.0).sin() > 0.0;
    for (b, mut border) in &mut badges {
        let Some(st) = states[b.0] else {
            continue;
        };
        let owner = st.owner.map_or(NEUTRAL, |t| t.color());
        let fought = st.contested || st.attacked;
        *border = BorderColor::all(if fought && blink { WARN } else { owner });
    }
    for (f, mut node, mut bg) in &mut fills {
        let Some(st) = states[f.0] else {
            continue;
        };
        let leader = if st.capture < 0.0 { Some(Team::Cobalt) } else if st.capture > 0.0 { Some(Team::Ember) } else { None };
        node.height = percent(100.0 * st.capture.abs().min(1.0));
        bg.0 = leader.map_or(Color::NONE, |t| t.color().with_alpha(0.55));
    }
}

fn update_score(local: Query<&Score, With<LocalPlayer>>, mut text: Single<&mut Text, With<ScoreText>>) {
    if let Ok(score) = local.single() {
        text.0 = format!("SCORE {}     {} KILLS   {} DEATHS", score.points, score.kills, score.deaths);
    }
}

/// While you're on a point that isn't fully yours: "CAPTURING C" / "NEUTRALISING C" / "C
/// CONTESTED", and how far along it is.
fn update_capture(
    local: Query<(&Position, &Health, &Team), With<LocalPlayer>>,
    cps: Query<(&ControlPoint, &PointState)>,
    time: Res<Time>,
    mut chip: Single<&mut Visibility, With<CaptureChip>>,
    mut label: Single<(&mut Text, &mut TextColor), With<CaptureLabel>>,
    mut fill: Single<(&mut Node, &mut BackgroundColor), With<CaptureFill>>,
) {
    let on = local.single().ok().filter(|(_, h, _)| h.is_alive()).and_then(|(pos, _, team)| {
        cps.iter().find(|(cp, _)| {
            let def = cp.def();
            def.home.is_none() && in_zone(&def, pos.0)
        }).map(|(cp, st)| (cp.def(), *st, *team))
    });
    let Some((def, st, team)) = on else {
        chip.set_if_neq(Visibility::Hidden);
        return;
    };
    chip.set_if_neq(Visibility::Inherited);
    let ours = (st.capture * team.sign()).clamp(-1.0, 1.0);
    let (text, color, progress) = if st.contested {
        let blink = (time.elapsed_secs() * 6.0).sin() > 0.0;
        (format!("{} CONTESTED", def.name), if blink { WARN } else { TEXT }, ours.abs())
    } else if st.owner == Some(team) && ours >= 1.0 {
        (format!("{} SECURED", def.name), team.color(), 1.0)
    } else if st.owner.is_some_and(|o| o != team) {
        (format!("NEUTRALISING {}", def.name), TEXT, 1.0 - ours.abs())
    } else {
        (format!("CAPTURING {}", def.name), team.color(), ours.max(0.0))
    };
    label.0.0 = text;
    label.1.0 = color;
    fill.0.width = percent(100.0 * progress);
    fill.1.0 = if st.contested { WARN } else { team.color() };
}

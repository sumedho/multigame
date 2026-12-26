//! The rest of the HUD's panels: connection status (top left), the kill feed (top right), the
//! death screen (respawn countdown, class and spawn point to pick), the mark on whoever killed you, and
//! the scoreboard (hold Tab).

use super::style::*;
use super::{Death, FeedEntry, HudState};
use crate::player::{LocalPlayer, is_mouse_captured};
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::*;
use shared::classes::Class;
use shared::conquest::{ControlPoint, MatchState, POINT_COUNT, PointState, Team, points};
use shared::protocol::*;
use shared::weapon::RESPAWN_TICKS;

pub const FEED_LINES: usize = 5;
const SCOREBOARD_REFRESH_SECS: f32 = 0.25;
/// How long connecting may take before we suggest why it isn't working.
const SLOW_CONNECT_SECS: f32 = 8.0;

#[derive(Component)]
struct StatusText;
/// One kill feed line: killer, how, victim.
#[derive(Component)]
struct FeedLine(usize);
#[derive(Component)]
struct FeedPart(usize, u8);
#[derive(Component)]
struct DeathScreen;
#[derive(Component)]
struct DeathTitle;
#[derive(Component)]
struct KilledBy;
#[derive(Component)]
struct KilledHow;
/// Marks where whoever killed you was standing.
#[derive(Component)]
struct KillerMark;
#[derive(Component)]
struct KillerMarkText;
#[derive(Component)]
struct RespawnFill;
#[derive(Component)]
struct RespawnText;
#[derive(Component)]
struct ClassChip(Class);
#[derive(Component)]
struct SpawnChip(usize);
#[derive(Component)]
pub struct Scoreboard;
#[derive(Component)]
struct ScoreColumn(Team);
#[derive(Component)]
struct ScoreHeader(Team);

fn chip_node() -> Node {
    Node {
        padding: UiRect::axes(px(9), px(3)),
        column_gap: px(5),
        align_items: AlignItems::Center,
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(3)),
        ..default()
    }
}

pub fn spawn(commands: &mut Commands) {
    commands.spawn((
        StatusText,
        Text::new(""),
        light(14.0),
        TextColor(MUTED),
        shadow(),
        Node { position_type: PositionType::Absolute, top: px(10), left: px(12), ..default() },
    ));

    // Kill feed.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(10),
            right: px(12),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::End,
            row_gap: px(3),
            ..default()
        })
        .with_children(|col| {
            for i in 0..FEED_LINES {
                col.spawn((
                    FeedLine(i),
                    Node {
                        column_gap: px(8),
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(px(8), px(2)),
                        border: UiRect::right(px(2)),
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(PLATE),
                    BorderColor::all(Color::NONE),
                    Visibility::Hidden,
                ))
                .with_children(|line| {
                    line.spawn((FeedPart(i, 0), Text::new(""), bold(15.0), TextColor(TEXT)));
                    line.spawn((FeedPart(i, 1), Text::new(""), light(13.0), TextColor(MUTED)));
                    line.spawn((FeedPart(i, 2), Text::new(""), bold(15.0), TextColor(TEXT)));
                });
            }
        });

    // The mark over whoever killed you: brackets round them and their name.
    commands
        .spawn((
            KillerMark,
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                width: px(200),
                margin: UiRect::left(px(-100)),
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_children(|m| {
            m.spawn((KillerMarkText, Text::new(""), bold(16.0), TextColor(DANGER), shadow()));
            m.spawn((
                Node { width: px(12), height: px(12), border: UiRect { right: px(3), bottom: px(3), ..default() }, ..default() },
                UiTransform { rotation: Rot2::degrees(45.0), ..default() },
                BorderColor::all(DANGER),
            ));
        });

    // Death screen.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            // (Low down: the camera's showing you who did it.)
            align_items: AlignItems::End,
            padding: UiRect::bottom(px(40)),
            ..default()
        })
        .with_children(|root| {
            root.spawn((
                DeathScreen,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(7),
                    padding: UiRect::axes(px(28), px(12)),
                    border: UiRect::top(px(3)),
                    border_radius: BorderRadius::all(px(5)),
                    min_width: px(440),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.02, 0.04, 0.07, 0.8)),
                BorderColor::all(DANGER),
                Visibility::Hidden,
            ))
            .with_children(|d| {
                d.spawn(Node { column_gap: px(12), align_items: AlignItems::Baseline, ..default() }).with_children(|r| {
                    r.spawn((DeathTitle, Text::new(""), bold(26.0), TextColor(DANGER), shadow()));
                    r.spawn((KilledBy, Text::new(""), bold(26.0), TextColor(TEXT), shadow()));
                });
                d.spawn((KilledHow, Text::new(""), font(17.0), TextColor(TEXT)));
                d.spawn(Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, row_gap: px(4), width: percent(100), ..default() })
                    .with_children(|r| {
                        bar(r, percent(100), 5.0, ACCENT, RespawnFill);
                        r.spawn((RespawnText, Text::new(""), light(14.0), TextColor(MUTED)));
                    });
                // Class: Q cycles.
                d.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, margin: UiRect::top(px(4)), ..default() }).with_children(|r| {
                    r.spawn((Text::new("CLASS"), bold(13.0), TextColor(MUTED), Node { width: px(70), ..default() }));
                    for class in Class::ALL {
                        r.spawn((ClassChip(class), chip_node(), BorderColor::all(TRACK), BackgroundColor(Color::NONE)))
                            .with_child((Text::new(class.name()), font(15.0), TextColor(TEXT)));
                    }
                    keycap(r, "Q");
                });
                // Spawn point: number keys.
                d.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                    r.spawn((Text::new("SPAWN AT"), bold(13.0), TextColor(MUTED), Node { width: px(70), ..default() }));
                    for i in 0..POINT_COUNT {
                        r.spawn((SpawnChip(i), chip_node(), BorderColor::all(TRACK), BackgroundColor(Color::NONE))).with_children(|c| {
                            c.spawn((Text::new(format!("{}", i + 1)), light(12.0), TextColor(MUTED)));
                            c.spawn((Text::new(points()[i].name.to_string()), bold(16.0), TextColor(TEXT)));
                        });
                    }
                });
                d.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                    keycap(r, "T");
                    r.spawn((Text::new("switch team"), light(14.0), TextColor(MUTED)));
                });
            });
        });

    // Scoreboard (hold Tab): one column per team.
    commands
        .spawn((
            Scoreboard,
            Node { position_type: PositionType::Absolute, top: percent(13), width: percent(100), justify_content: JustifyContent::Center, ..default() },
            Visibility::Hidden,
            GlobalZIndex(50),
        ))
        .with_children(|p| {
            p.spawn((
                Node { column_gap: px(28), padding: UiRect::all(px(18)), border_radius: BorderRadius::all(px(6)), ..default() },
                BackgroundColor(Color::srgba(0.02, 0.04, 0.07, 0.94)),
            ))
            .with_children(|board| {
                for team in [Team::Cobalt, Team::Ember] {
                    board
                        .spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(3), width: px(340), ..default() })
                        .with_children(|col| {
                            col.spawn((
                                Node { justify_content: JustifyContent::SpaceBetween, border: UiRect::bottom(px(2)), padding: UiRect::bottom(px(4)), margin: UiRect::bottom(px(4)), ..default() },
                                BorderColor::all(team.color()),
                            ))
                            .with_children(|h| {
                                h.spawn((Text::new(team.name().to_uppercase()), bold(22.0), TextColor(team.color())));
                                h.spawn((ScoreHeader(team), Text::new(""), font(16.0), TextColor(MUTED)));
                            });
                            col.spawn(score_row(("NAME", "CLASS", "SCORE", "K", "D"), MUTED, true));
                            col.spawn((ScoreColumn(team), Node { flex_direction: FlexDirection::Column, row_gap: px(2), ..default() }));
                        });
                }
            });
        });
}

/// A scoreboard row: name, class, score, kills, deaths.
fn score_row(cells: (&str, &str, &str, &str, &str), color: Color, header: bool) -> impl Bundle {
    let f = |size| if header { bold(12.0) } else { font(size) };
    let cell = |text: &str, width: f32, end: bool| {
        (
            Node { width: px(width), justify_content: if end { JustifyContent::End } else { JustifyContent::Start }, ..default() },
            children![(Text::new(text), f(16.0), TextColor(color))],
        )
    };
    (
        Node { padding: UiRect::axes(px(6), px(1)), border_radius: BorderRadius::all(px(2)), ..default() },
        BackgroundColor(Color::NONE),
        children![
            cell(cells.0, 170.0, false),
            cell(cells.1, 90.0, false),
            cell(cells.2, 56.0, true),
            cell(cells.3, 34.0, true),
            cell(cells.4, 34.0, true)
        ],
    )
}

pub struct ScreensPlugin;

impl Plugin for ScreensPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (mark_killer, update_status, update_kill_feed, update_death_screen, update_scoreboard)
                .after(super::receive_combat_messages)
                .run_if(in_state(crate::GameState::Playing)),
        );
    }
}

fn update_status(
    mut text: Single<(&mut Text, &mut TextColor), With<StatusText>>,
    local: Query<(), With<LocalPlayer>>,
    remotes: Query<(), (With<Interpolated>, With<PlayerId>)>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    time: Res<Time<Real>>,
    mut waiting: Local<f32>,
) {
    let (text, color) = &mut *text;
    *waiting = if local.is_empty() { *waiting + time.delta_secs() } else { 0.0 };
    let captured = is_mouse_captured(&cursor);
    text.0 = if local.is_empty() {
        // (A server built from other source ignores us, just like one that isn't there: see
        // `shared::PROTOCOL_ID`.)
        if *waiting < SLOW_CONNECT_SECS {
            "Connecting...".to_string()
        } else {
            "Still connecting... Is the server running, and the same version as this game?".to_string()
        }
    } else if !captured {
        "CLICK TO PLAY".to_string()
    } else {
        format!("{} players   |   Z ping   M map   Tab scores   Esc release mouse", remotes.iter().count() + 1)
    };
    color.0 = if captured || local.is_empty() { MUTED } else { ACCENT };
}

fn team_color(team: Option<Team>) -> Color {
    team.map_or(TEXT, |t| t.color())
}

fn update_kill_feed(
    time: Res<Time>,
    mut hud: ResMut<HudState>,
    mut lines: Query<(&FeedLine, &mut Visibility, &mut BorderColor)>,
    mut parts: Query<(&FeedPart, &mut Text, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    hud.kill_feed.iter_mut().for_each(|e| e.ttl -= dt);
    hud.kill_feed.retain(|e| e.ttl > 0.0);
    let start = hud.kill_feed.len().saturating_sub(FEED_LINES);
    let shown: &[FeedEntry] = &hud.kill_feed[start..];
    for (line, mut vis, mut border) in &mut lines {
        let entry = shown.get(line.0);
        vis.set_if_neq(if entry.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        // Highlight the ones you're in.
        let mine = entry.is_some_and(|e| e.killer.0 == "You" || e.victim.0 == "You");
        *border = BorderColor::all(if mine { ACCENT } else { Color::NONE });
    }
    for (part, mut text, mut color) in &mut parts {
        let Some(e) = shown.get(part.0) else {
            continue;
        };
        // Killed themselves: just "how" and who.
        let suicide = e.killer.0 == e.victim.0;
        (text.0, color.0) = match part.1 {
            0 if suicide => (String::new(), TEXT),
            0 => (e.killer.0.clone(), team_color(e.killer.1)),
            1 => (e.how.trim_matches(|c| c == '[' || c == ']').to_string(), MUTED),
            _ => (e.victim.0.clone(), team_color(e.victim.1)),
        };
    }
}

/// The death screen's words: "KILLED BY", who, and how ("Recon   |   marksman rifle, headshot   |
/// 84 m away   |   37 health left").
fn death_card(death: Option<&Death>) -> (&'static str, String, String) {
    let Some(d) = death else {
        return ("ELIMINATED", String::new(), String::new());
    };
    let how = if d.headshot { format!("{}, headshot", d.how) } else { d.how.to_string() };
    let Some(k) = &d.by else {
        return ("ELIMINATED", String::new(), how);
    };
    let mut parts = Vec::new();
    parts.extend(k.class.map(|c| c.name().to_string()));
    parts.push(how);
    parts.push(format!("{:.0} m away", k.metres));
    parts.push(if k.hp == 0 { "died too".into() } else { format!("{} health left", k.hp) });
    ("KILLED BY", k.name.clone(), parts.join("   |   "))
}

/// Shows where whoever killed you was standing when they did (not where they've got to since).
fn mark_killer(
    time: Res<Time>,
    death: Res<crate::story::LastDeath>,
    hud: Res<HudState>,
    local: Query<&Health, With<LocalPlayer>>,
    camera: Query<(&Camera, &GlobalTransform), With<crate::player::FpsCamera>>,
    scale: Res<UiScale>,
    mut mark: Single<(&mut Node, &mut Visibility), With<KillerMark>>,
    mut text: Single<&mut Text, With<KillerMarkText>>,
) {
    let dead = local.single().is_ok_and(|h| !h.is_alive()) && time.elapsed_secs() - death.when < 6.0;
    let at = death.killer_at.filter(|_| dead).zip(camera.single().ok()).and_then(|(at, (camera, t))| camera.world_to_viewport(t, at + Vec3::Y * 2.1).ok());
    let Some(at) = at else {
        mark.1.set_if_neq(Visibility::Hidden);
        return;
    };
    mark.1.set_if_neq(Visibility::Inherited);
    let at = at / scale.0;
    (mark.0.left, mark.0.top) = (px(at.x), px(at.y - 38.0));
    text.0 = hud.death.as_ref().and_then(|d| d.by.as_ref()).map_or(String::new(), |k| k.name.clone());
}

fn update_death_screen(
    local: Query<(&Health, &Team, &Class), With<LocalPlayer>>,
    class_choice: Res<crate::conquest::ClassChoice>,
    cps: Query<(&ControlPoint, &PointState)>,
    others: Query<(&Team, &Health, &Position), (With<PlayerId>, Without<LocalPlayer>)>,
    choice: Res<crate::conquest::SpawnChoice>,
    hud: Res<HudState>,
    mut screen: Single<&mut Visibility, With<DeathScreen>>,
    mut texts: ParamSet<(
        Single<&mut Text, With<DeathTitle>>,
        Single<(&mut Text, &mut TextColor), With<KilledBy>>,
        Single<&mut Text, With<KilledHow>>,
        Single<&mut Text, With<RespawnText>>,
    )>,
    mut fill: Single<&mut Node, With<RespawnFill>>,
    mut class_chips: Query<(&ClassChip, &mut BorderColor, &mut BackgroundColor), Without<SpawnChip>>,
    mut spawn_chips: Query<(&SpawnChip, &mut Node, &mut BorderColor, &mut BackgroundColor), (Without<ClassChip>, Without<RespawnFill>)>,
) {
    let Ok((health, team, class)) = local.single() else {
        return;
    };
    if health.is_alive() {
        screen.set_if_neq(Visibility::Hidden);
        return;
    }
    screen.set_if_neq(Visibility::Inherited);
    let (title, name, how) = death_card(hud.death.as_ref());
    texts.p0().0 = title.into();
    {
        let mut by = texts.p1();
        by.0.0 = name.to_uppercase();
        by.1.0 = team_color(hud.death.as_ref().and_then(|d| d.by.as_ref()).and_then(|k| k.team));
    }
    texts.p2().0 = how;
    let secs = health.respawn_in as f32 / shared::FIXED_TIMESTEP_HZ as f32;
    texts.p3().0 = format!("respawning in {secs:.1}s");
    fill.width = percent(100.0 * (1.0 - health.respawn_in as f32 / RESPAWN_TICKS as f32));

    let picked = class_choice.0.unwrap_or(*class);
    for (chip, mut border, mut bg) in &mut class_chips {
        let on = chip.0 == picked;
        *border = BorderColor::all(if on { ACCENT } else { TRACK });
        bg.0 = if on { ACCENT.with_alpha(0.2) } else { Color::NONE };
    }
    // The points you can spawn at, with the one you'll get highlighted.
    let spawnable = shared::conquest::spawnable(cps);
    let enemies: Vec<Vec3> = others.iter().filter(|(t, h, _)| *t != team && h.is_alive()).map(|(.., p)| p.0).collect();
    let chosen = shared::conquest::spawn_point(*team, choice.0, &spawnable, &enemies);
    for (chip, mut node, mut border, mut bg) in &mut spawn_chips {
        node.display = if shared::conquest::can_spawn_at(chip.0, *team, &spawnable, &enemies) { Display::Flex } else { Display::None };
        let on = chip.0 == chosen;
        *border = BorderColor::all(if on { team.color() } else { TRACK });
        bg.0 = if on { team.color().with_alpha(0.25) } else { Color::NONE };
    }
}

fn update_scoreboard(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut board: Single<&mut Visibility, With<Scoreboard>>,
    players: Query<(&Team, &Score, &Health, Option<&PlayerName>, Option<&Class>, Has<LocalPlayer>), With<PlayerId>>,
    matches: Query<&MatchState>,
    columns: Query<(Entity, &ScoreColumn)>,
    mut headers: Query<(&ScoreHeader, &mut Text)>,
    mut since_refresh: Local<f32>,
    mut commands: Commands,
) {
    if !keys.pressed(KeyCode::Tab) {
        board.set_if_neq(Visibility::Hidden);
        *since_refresh = SCOREBOARD_REFRESH_SECS;
        return;
    }
    board.set_if_neq(Visibility::Inherited);
    *since_refresh += time.delta_secs();
    if *since_refresh < SCOREBOARD_REFRESH_SECS {
        return;
    }
    *since_refresh = 0.0;
    let tickets = matches.single().map(|m| m.tickets).unwrap_or_default();
    for (h, mut text) in &mut headers {
        text.0 = format!("{} tickets", tickets[h.0.index()]);
    }
    for (column, ScoreColumn(team)) in &columns {
        let mut rows: Vec<_> = players.iter().filter(|(t, ..)| *t == team).collect();
        // Highest score first, then most kills, then fewest deaths.
        rows.sort_by_key(|(_, score, ..)| (core::cmp::Reverse(score.points), core::cmp::Reverse(score.kills), score.deaths));
        commands.entity(column).despawn_related::<Children>();
        commands.entity(column).with_children(|list| {
            for (_, score, health, name, class, me) in rows {
                let color = if me {
                    ACCENT
                } else if health.is_alive() {
                    TEXT
                } else {
                    MUTED
                };
                let (s, k, d) = (score.points.to_string(), score.kills.to_string(), score.deaths.to_string());
                let cells = (name.map_or("?", |n| n.0.as_str()), class.map_or("", |c| c.name()), s.as_str(), k.as_str(), d.as_str());
                let mut row = list.spawn(score_row(cells, color, false));
                if me {
                    row.insert(BackgroundColor(ACCENT.with_alpha(0.12)));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::Killer;

    #[test]
    fn the_death_card_says_who_and_how() {
        let by = Killer { name: "Kestrel".into(), team: Some(Team::Ember), class: Some(Class::Recon), metres: 84.4, hp: 37 };
        let shot = Death { by: Some(by), how: "marksman rifle", headshot: true };
        let (title, name, how) = death_card(Some(&shot));
        assert_eq!((title, name.as_str()), ("KILLED BY", "Kestrel"));
        assert_eq!(how, "Recon   |   marksman rifle, headshot   |   84 m away   |   37 health left");
        let fell = Death { by: None, how: "crashed", headshot: false };
        assert_eq!(death_card(Some(&fell)), ("ELIMINATED", String::new(), "crashed".into()));
    }
}

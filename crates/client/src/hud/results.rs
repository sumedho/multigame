//! The end of a round: the rest of the HUD goes away, VICTORY or DEFEAT over the loser's flagship
//! coming down, then who did best at what, how you did, and the count to the next round.

use super::screens::Scoreboard;
use super::style::*;
use crate::player::LocalPlayer;
use crate::story::Story;
use bevy::prelude::*;
use shared::classes::Class;
use shared::conquest::{MatchState, Team};
use shared::protocol::*;

/// Seconds after the round's won: the title comes up, then the results.
const TITLE_AT: f32 = 0.3;
const RESULTS_AT: f32 = 7.0;
const RISE_SECS: f32 = 0.45;

/// A part of the HUD that stays at the end of a round.
#[derive(Component)]
struct Stays;
#[derive(Component)]
struct Banner;
#[derive(Component)]
struct BannerTitle;
#[derive(Component)]
struct BannerSub;
#[derive(Component)]
struct Results;
#[derive(Component)]
struct Best;
#[derive(Component)]
struct Yours;
#[derive(Component)]
struct NextRound;

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn((
            Stays,
            Node {
                position_type: PositionType::Absolute,
                top: px(56),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|row| {
            row.spawn((
                Banner,
                Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
                UiTransform::default(),
                Visibility::Hidden,
            ))
            .with_children(|b| {
                b.spawn((BannerTitle, Text::new(""), bold(84.0), TextColor(TEXT), shadow()));
                b.spawn((BannerSub, Text::new(""), font(22.0), TextColor(TEXT), shadow()));
            });
        });
    commands
        .spawn((
            Stays,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(46),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|row| {
            row.spawn((
                Results,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(12),
                    padding: UiRect::axes(px(26), px(18)),
                    border: UiRect::top(px(3)),
                    border_radius: BorderRadius::all(px(5)),
                    ..default()
                },
                UiTransform::default(),
                BackgroundColor(Color::srgba(0.02, 0.04, 0.07, 0.88)),
                BorderColor::all(ACCENT),
                Visibility::Hidden,
            ))
            .with_children(|r| {
                r.spawn((Best, Node { column_gap: px(12), ..default() }));
                r.spawn((Yours, Node { column_gap: px(26), align_items: AlignItems::Center, ..default() }));
                r.spawn((NextRound, Text::new(""), light(15.0), TextColor(MUTED)));
            });
        });
}

pub struct ResultsPlugin;

impl Plugin for ResultsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (clear_the_rest, show_results).run_if(in_state(crate::GameState::Playing)));
    }
}

/// Everything else on the screen goes while the end is being watched (but Tab still works).
#[allow(clippy::type_complexity)]
fn clear_the_rest(
    story: Res<Story>,
    mut roots: Query<(Entity, &mut Node), (Without<ChildOf>, Without<Stays>, Without<Scoreboard>)>,
    mut hidden: Local<Vec<(Entity, Display)>>,
) {
    if story.watching() {
        for (e, mut node) in &mut roots {
            if node.display != Display::None {
                hidden.push((e, node.display));
                node.display = Display::None;
            }
        }
    } else {
        for (e, display) in hidden.drain(..) {
            if let Ok((_, mut node)) = roots.get_mut(e) {
                node.display = display;
            }
        }
    }
}

/// What someone can be best at.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Honour {
    Overall,
    Kills,
    Objective,
    Support,
}

impl Honour {
    const ALL: [Honour; 4] = [Honour::Overall, Honour::Kills, Honour::Objective, Honour::Support];

    fn title(self) -> &'static str {
        match self {
            Honour::Overall => "BEST PLAYER",
            Honour::Kills => "MOST KILLS",
            Honour::Objective => "POINT TAKER",
            Honour::Support => "BEST SUPPORT",
        }
    }

    fn of(self, s: &Score) -> u16 {
        match self {
            Honour::Overall => s.points,
            Honour::Kills => s.kills,
            Honour::Objective => s.objective,
            Honour::Support => s.support,
        }
    }

    fn what(self, n: u16) -> String {
        match self {
            Honour::Overall => format!("{n} points"),
            Honour::Kills => format!("{n} kill{}", if n == 1 { "" } else { "s" }),
            Honour::Objective => format!("{n} on points"),
            Honour::Support => format!("{n} for helping"),
        }
    }
}

/// Who was best at it, by place in `scores` (nobody, if nobody did any). Ties go to more points,
/// then fewer deaths.
fn best(at: Honour, scores: &[Score]) -> Option<usize> {
    (0..scores.len())
        .filter(|i| at.of(&scores[*i]) > 0)
        .max_by_key(|i| (at.of(&scores[*i]), scores[*i].points, core::cmp::Reverse(scores[*i].deaths), core::cmp::Reverse(*i)))
}

/// Someone's place by points (1 = first; equals share it).
fn place(points: u16, scores: &[Score]) -> usize {
    1 + scores.iter().filter(|s| s.points > points).count()
}

fn ordinal(n: usize) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show_results(
    story: Res<Story>,
    state: Query<&MatchState>,
    players: Query<(&Team, &Score, Option<&PlayerName>, Option<&Class>, Has<LocalPlayer>), With<PlayerId>>,
    mut banner: Single<(&mut Visibility, &mut UiTransform), (With<Banner>, Without<Results>)>,
    mut title: Single<(&mut Text, &mut TextColor), (With<BannerTitle>, Without<BannerSub>, Without<NextRound>)>,
    mut sub: Single<&mut Text, (With<BannerSub>, Without<BannerTitle>, Without<NextRound>)>,
    mut results: Single<(&mut Visibility, &mut UiTransform, &mut BorderColor), (With<Results>, Without<Banner>)>,
    lists: (Single<Entity, With<Best>>, Single<Entity, With<Yours>>),
    mut next: Single<&mut Text, (With<NextRound>, Without<BannerTitle>, Without<BannerSub>)>,
    mut filled: Local<bool>,
    mut commands: Commands,
) {
    let (Some(loser), Some(m)) = (story.loser, state.iter().next()) else {
        banner.0.set_if_neq(Visibility::Hidden);
        results.0.set_if_neq(Visibility::Hidden);
        *filled = false;
        return;
    };
    let winner = loser.other();
    let rows: Vec<_> = players.iter().collect();
    let me = rows.iter().find(|r| r.4);

    let since = story.over - TITLE_AT;
    banner.0.set_if_neq(if since >= 0.0 { Visibility::Inherited } else { Visibility::Hidden });
    // It lands: big, then down to size.
    let k = (since / 0.22).clamp(0.0, 1.0);
    banner.1.scale = Vec2::splat(1.0 + 0.9 * (1.0 - k) * (1.0 - k));
    let (word, colour) = match me {
        Some((team, ..)) if **team == winner => ("VICTORY", ACCENT),
        Some(_) => ("DEFEAT", DANGER),
        None => ("ROUND OVER", TEXT),
    };
    title.0.0 = word.into();
    title.1.0 = colour.with_alpha(k);
    sub.0 = format!("{} wins with {} tickets left", winner.name(), m.tickets[winner.index()]);

    let since = story.over - RESULTS_AT;
    if since < 0.0 {
        results.0.set_if_neq(Visibility::Hidden);
        return;
    }
    results.0.set_if_neq(Visibility::Inherited);
    let k = (since / RISE_SECS).min(1.0);
    results.1.translation = Val2::px(0.0, 60.0 * (1.0 - k) * (1.0 - k));
    *results.2 = BorderColor::all(winner.color());
    next.0 = format!("next round in {:.0}s     Tab: everyone's scores", (m.restart_in as f32 / shared::FIXED_TIMESTEP_HZ as f32).ceil());
    if core::mem::replace(&mut *filled, true) {
        return;
    }

    let scores: Vec<Score> = rows.iter().map(|r| *r.1).collect();
    commands.entity(*lists.0).despawn_related::<Children>().with_children(|list| {
        for honour in Honour::ALL {
            let Some((team, score, name, class, mine)) = best(honour, &scores).map(|i| rows[i]) else {
                continue;
            };
            list.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    width: px(196),
                    padding: UiRect::axes(px(8), px(8)),
                    border: UiRect::bottom(px(3)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(if mine { ACCENT.with_alpha(0.16) } else { Color::srgba(1.0, 1.0, 1.0, 0.05) }),
                BorderColor::all(team.color()),
            ))
            .with_children(|card| {
                card.spawn((Text::new(honour.title()), bold(13.0), TextColor(MUTED)));
                let name = if mine { "You" } else { name.map_or("?", |n| n.0.as_str()) };
                card.spawn((Text::new(name), bold(20.0), TextLayout::no_wrap(), TextColor(if mine { ACCENT } else { team.color() })));
                card.spawn((Text::new(class.map_or("", |c| c.name())), light(13.0), TextColor(MUTED)));
                card.spawn((Text::new(honour.what(honour.of(score))), font(16.0), TextColor(TEXT)));
            });
        }
    });
    commands.entity(*lists.1).despawn_related::<Children>().with_children(|list| {
        let Some((_, s, ..)) = me else {
            return;
        };
        let cells = [
            ("YOU CAME", format!("{} of {}", ordinal(place(s.points, &scores)), scores.len())),
            ("SCORE", s.points.to_string()),
            ("KILLS", s.kills.to_string()),
            ("DEATHS", s.deaths.to_string()),
            ("ASSISTS", s.assists.to_string()),
            ("ON POINTS", s.objective.to_string()),
            ("HELPING", s.support.to_string()),
        ];
        for (label, value) in cells {
            list.spawn(Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() }).with_children(|c| {
                c.spawn((Text::new(label), bold(12.0), TextColor(MUTED)));
                c.spawn((Text::new(value), bold(24.0), TextColor(ACCENT)));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honours_go_to_the_best() {
        let s = |points, kills, deaths, objective, support| Score { points, kills, deaths, objective, support, assists: 0 };
        let scores = [s(500, 5, 3, 0, 0), s(900, 2, 9, 700, 0), s(500, 5, 1, 0, 0)];
        assert_eq!(best(Honour::Overall, &scores), Some(1));
        assert_eq!(best(Honour::Kills, &scores), Some(2), "level on kills and points: fewer deaths");
        assert_eq!(best(Honour::Objective, &scores), Some(1));
        assert_eq!(best(Honour::Support, &scores), None, "nobody did any");
        assert_eq!((place(900, &scores), place(500, &scores)), (1, 2));
    }

    #[test]
    fn places_read_right() {
        let all = [1, 2, 3, 4, 11, 12, 13, 21, 22].map(ordinal);
        assert_eq!(all, ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd"]);
    }
}

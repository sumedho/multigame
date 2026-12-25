//! Points as you earn them: a short "+100 KILL" line under the crosshair for each award (kills,
//! assists, captures, healing, repairs...: see `ScoreReason`), stacking and fading.

use super::style::*;
use bevy::prelude::*;
use lightyear::prelude::*;
use shared::protocol::ScoreAwarded;

/// How long a line stays, and the last part of that it spends fading.
const POPUP_SECS: f32 = 2.6;
const FADE_SECS: f32 = 0.6;
/// At most this many lines at once (the oldest go first).
const MAX_LINES: usize = 5;

/// The column the lines stack in.
#[derive(Component)]
struct ScoreFeed;

#[derive(Component)]
struct ScorePopup {
    left: f32,
}

pub struct ScoreHudPlugin;

impl Plugin for ScoreHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (show_awards, fade_popups).chain().run_if(in_state(crate::GameState::Playing)));
    }
}

pub fn spawn(commands: &mut Commands) {
    commands.spawn((
        ScoreFeed,
        Node {
            position_type: PositionType::Absolute,
            left: percent(50),
            top: percent(58),
            width: px(320),
            margin: UiRect::left(px(-160)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(1),
            ..default()
        },
    ));
}

fn show_awards(
    mut awards: Query<&mut MessageReceiver<ScoreAwarded>, With<Client>>,
    feed: Query<Entity, With<ScoreFeed>>,
    popups: Query<(Entity, &ScorePopup)>,
    mut commands: Commands,
) {
    let Ok(feed) = feed.single() else {
        return;
    };
    let mut shown = popups.iter().count();
    for mut receiver in &mut awards {
        for award in receiver.receive() {
            // Too many: drop the one that's nearest gone.
            if shown >= MAX_LINES
                && let Some((oldest, _)) = popups.iter().min_by(|a, b| a.1.left.total_cmp(&b.1.left))
            {
                commands.entity(oldest).despawn();
            }
            shown += 1;
            let big = award.reason.points() >= 100;
            commands.entity(feed).with_child((
                ScorePopup { left: POPUP_SECS },
                Text::new(format!("+{}  {}", award.reason.points(), award.reason.label())),
                if big { bold(17.0) } else { font(14.0) },
                TextColor(if big { ACCENT } else { TEXT }),
                shadow(),
            ));
        }
    }
}

fn fade_popups(time: Res<Time>, mut popups: Query<(Entity, &mut ScorePopup, &mut TextColor)>, mut commands: Commands) {
    for (entity, mut popup, mut color) in &mut popups {
        popup.left -= time.delta_secs();
        if popup.left <= 0.0 {
            commands.entity(entity).despawn();
        } else {
            color.0.set_alpha((popup.left / FADE_SECS).min(1.0));
        }
    }
}

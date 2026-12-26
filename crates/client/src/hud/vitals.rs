//! Bottom left: you. Your class, a segmented health bar (10 points a segment) whose lost part
//! lingers white for a moment before draining, so you can see how big a hit was, and a breath bar
//! while you're out of your depth. Low health turns the bar red and pulses a red vignette.

use super::style::*;
use crate::player::LocalPlayer;
use bevy::prelude::*;
use bevy::ui::{ColorStop, RadialGradient, RadialGradientShape, UiPosition};
use shared::classes::Class;
use shared::protocol::*;

const SEGMENTS: usize = 10;
/// How long the white "damage taken" part waits before draining, and how fast it drains (hp/s).
const GHOST_HOLD: f32 = 0.45;
const GHOST_DRAIN: f32 = 90.0;
const LOW_HEALTH: u16 = 30;

#[derive(Component)]
pub struct VitalsPanel;
#[derive(Component)]
struct ClassLabel;
#[derive(Component)]
struct NextClassLabel;
#[derive(Component)]
struct HealthNumber;
#[derive(Component)]
struct HealthSeg(usize);
#[derive(Component)]
struct HealthGhost(usize);
#[derive(Component)]
struct BreathRow;
#[derive(Component)]
struct BreathFill;
/// The full-screen red: a flash when you're hit, a pulse at low health, a tint while dead.
#[derive(Component)]
pub struct Vignette;

pub fn spawn(commands: &mut Commands) {
    // Underneath everything else.
    commands.spawn((
        Vignette,
        Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() },
        BackgroundGradient::default(),
    ));
    commands
        .spawn((
            VitalsPanel,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(18),
                left: px(18),
                ..plate_node(UiRect::left(px(3)), UiRect::new(px(12), px(14), px(6), px(9)))
            },
            plate(),
        ))
        .with_children(|p| {
            p.spawn(Node { column_gap: px(10), align_items: AlignItems::Baseline, ..default() }).with_children(|r| {
                r.spawn((ClassLabel, Text::new(""), bold(15.0), TextColor(ACCENT)));
                r.spawn((NextClassLabel, Text::new(""), light(13.0), TextColor(MUTED)));
            });
            p.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                r.spawn((
                    HealthNumber,
                    Text::new("100"),
                    bold(40.0),
                    TextColor(TEXT),
                    shadow(),
                    Node { min_width: px(62), ..default() },
                ));
                r.spawn(Node { column_gap: px(3), ..default() }).with_children(|segs| {
                    for i in 0..SEGMENTS {
                        segs.spawn((
                            Node {
                                width: px(19),
                                height: px(16),
                                overflow: Overflow::clip(),
                                border_radius: BorderRadius::all(px(1.5)),
                                ..default()
                            },
                            BackgroundColor(TRACK),
                        ))
                        .with_children(|s| {
                            let fill = || Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() };
                            s.spawn((HealthGhost(i), fill(), BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.85))));
                            s.spawn((HealthSeg(i), fill(), BackgroundColor(ACCENT)));
                        });
                    }
                });
            });
            p.spawn((BreathRow, Node { column_gap: px(8), align_items: AlignItems::Center, display: Display::None, ..default() }))
                .with_children(|r| {
                    r.spawn((Text::new("AIR"), bold(13.0), TextColor(Color::srgb(0.6, 0.85, 1.0))));
                    bar(r, px(200), 6.0, Color::srgb(0.6, 0.85, 1.0), BreathFill);
                });
        });
}

pub struct VitalsPlugin;

impl Plugin for VitalsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_health, update_class, update_breath, update_vignette).run_if(in_state(crate::GameState::Playing)));
    }
}

/// The white "just lost" part of the bar: where it is, and how long until it starts draining.
#[derive(Default)]
struct Ghost {
    hp: f32,
    hold: f32,
    last: u16,
}

fn update_health(
    local: Query<&Health, With<LocalPlayer>>,
    time: Res<Time>,
    mut ghost: Local<Ghost>,
    mut number: Single<(&mut Text, &mut TextColor), With<HealthNumber>>,
    mut segs: Query<(&HealthSeg, &mut Node, &mut BackgroundColor), Without<HealthGhost>>,
    mut ghosts: Query<(&HealthGhost, &mut Node), Without<HealthSeg>>,
) {
    let Ok(health) = local.single() else {
        return;
    };
    let hp = if health.is_alive() { health.hp } else { 0 };
    let dt = time.delta_secs();
    if hp >= ghost.last && hp as f32 >= ghost.hp {
        // Healed (or respawned): nothing lingers.
        ghost.hp = hp as f32;
    } else if hp < ghost.last {
        // A fresh hit: hold the white part a moment (from where the bar was).
        ghost.hold = 0.0;
    } else if ghost.hold < GHOST_HOLD {
        ghost.hold += dt;
    } else {
        ghost.hp = (ghost.hp - GHOST_DRAIN * dt).max(hp as f32);
    }
    ghost.last = hp;
    let (text, color) = &mut *number;
    text.0 = format!("{hp}");
    let low = hp <= LOW_HEALTH;
    let pulse = 0.65 + 0.35 * (time.elapsed_secs() * 7.0).sin().abs();
    color.0 = if low { mix(TEXT, DANGER, pulse) } else { TEXT };
    let seg_value = |v: f32, i: usize| ((v - i as f32 * 10.0) / 10.0).clamp(0.0, 1.0);
    let fill_color = if low { DANGER.with_alpha(pulse) } else { ACCENT };
    for (seg, mut node, mut bg) in &mut segs {
        node.width = percent(100.0 * seg_value(hp as f32, seg.0));
        bg.0 = fill_color;
    }
    for (g, mut node) in &mut ghosts {
        node.width = percent(100.0 * seg_value(ghost.hp, g.0));
    }
}

fn update_class(
    local: Query<&Class, With<LocalPlayer>>,
    choice: Res<crate::conquest::ClassChoice>,
    mut label: Single<&mut Text, (With<ClassLabel>, Without<NextClassLabel>)>,
    mut next: Single<&mut Text, (With<NextClassLabel>, Without<ClassLabel>)>,
) {
    let Ok(class) = local.single() else {
        return;
    };
    label.0 = class.name().to_uppercase();
    next.0 = match choice.0 {
        Some(c) if c != *class => format!("next life: {}  (Q)", c.name()),
        _ => String::new(),
    };
}

fn update_breath(
    local: Query<(&Breath, &Position, &Health), With<LocalPlayer>>,
    mut row: Single<&mut Node, (With<BreathRow>, Without<BreathFill>)>,
    mut fill: Single<(&mut Node, &mut BackgroundColor), With<BreathFill>>,
) {
    let Ok((breath, pos, health)) = local.single() else {
        return;
    };
    let swimming = health.is_alive() && shared::terrain::is_swimming(pos.0);
    let low_air = breath.0 < BREATH_TICKS;
    row.display = if swimming || (health.is_alive() && low_air) { Display::Flex } else { Display::None };
    let f = breath.0 as f32 / BREATH_TICKS as f32;
    fill.0.width = percent(100.0 * f);
    fill.1.0 = if f < 0.4 { DANGER } else { Color::srgb(0.6, 0.85, 1.0) };
}

fn update_vignette(
    local: Query<&Health, With<LocalPlayer>>,
    hud: Res<super::HudState>,
    time: Res<Time>,
    mut vignette: Single<&mut BackgroundGradient, With<Vignette>>,
) {
    let Ok(health) = local.single() else {
        return;
    };
    let low = health.is_alive() && health.hp <= LOW_HEALTH;
    let pulse = if low { 0.3 + 0.12 * (time.elapsed_secs() * 4.0).sin() } else { 0.0 };
    // (Not so much that you can't see who did it.)
    let dead = if health.is_alive() { 0.0 } else { 0.16 };
    let strength = (hud.damage_flash * 0.6).max(pulse).max(dead);
    // Clear in the middle, red towards the edges.
    let red = Color::srgba(0.75, 0.0, 0.0, strength);
    vignette.0 = if strength <= 0.001 {
        vec![]
    } else {
        vec![
            RadialGradient::new(UiPosition::CENTER, RadialGradientShape::FarthestCorner, vec![
                ColorStop::percent(Color::srgba(0.75, 0.0, 0.0, 0.0), 62),
                ColorStop::percent(red, 100),
            ])
            .into(),
        ]
    };
}

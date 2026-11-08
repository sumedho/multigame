//! Heads-up display: crosshair and hit marker, health, ammo, score, kill feed, the direction you're
//! being shot from, and the death screen.

use crate::player::{FpsCamera, LocalPlayer, is_mouse_captured};
use crate::sound::{PlaySfx, Sfx};
use avian3d::prelude as av;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::*;
use shared::conquest::{ControlPoint, MatchState, POINT_COUNT, PointState, Team, in_zone, points};
use shared::protocol::*;
use shared::vehicle::{ENTER_RANGE, Seat, Seated, Vehicle, VehicleHealth, VehicleWeapon};
use shared::classes::{Class, Gadget, JET_FUEL};
use shared::weapon::MAX_HEALTH;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudState>()
            .add_systems(OnEnter(crate::GameState::Playing), spawn_hud)
            .add_systems(
                Update,
                (
                    receive_combat_messages,
                    (
                        update_status,
                        update_vitals,
                        update_hitmarker,
                        update_damage_indicators,
                        update_kill_feed,
                        update_death_screen,
                        update_vehicle_text,
                        hide_infantry_hud,
                        update_conquest_bar,
                        update_capture_text,
                        update_round_text,
                        update_gadget_text,
                        update_scoreboard,
                        update_sights,
                    ),
                )
                    .chain(),
            );
    }
}

/// Name for a player we know nothing more about (e.g. they've left).
fn unknown_name(peer: PeerId) -> String {
    format!("Player-{:04X}", peer.to_bits() & 0xFFFF)
}

#[derive(Resource, Default)]
struct HudState {
    /// Seconds left on the hit marker.
    hitmarker: f32,
    hitmarker_kill: bool,
    hitmarker_headshot: bool,
    /// Red screen flash when you take damage, 0..1.
    damage_flash: f32,
    kill_feed: Vec<FeedEntry>,
    /// Who killed you last (None if nobody else did, e.g. a crash).
    last_killer: Option<String>,
}

#[derive(Component)]
struct StatusText;
#[derive(Component)]
struct HealthText;
#[derive(Component)]
struct HealthBar;
#[derive(Component)]
struct AmmoText;
#[derive(Component)]
struct ReloadText;
#[derive(Component)]
struct ScoreText;
/// One of the kill feed's lines; its three spans are killer, cause and victim.
#[derive(Component)]
struct FeedLine(usize);
/// A span in the top bar: tickets for a team, or a control point letter.
#[derive(Component)]
enum BarSpan {
    Tickets(Team),
    Point(usize),
}
#[derive(Component)]
struct CaptureText;
#[derive(Component)]
struct GadgetText;

/// The ammo/class/gadget panel, hidden while in a vehicle (the vehicle text replaces it).
#[derive(Component)]
struct InfantryPanel;
#[derive(Component)]
struct RoundText;

struct FeedEntry {
    killer: (String, Option<Team>),
    how: &'static str,
    victim: (String, Option<Team>),
    ttl: f32,
}

const FEED_LINES: usize = 5;
const NEUTRAL: Color = Color::srgb(0.85, 0.85, 0.85);

fn team_color(team: Option<Team>) -> Color {
    team.map_or(Color::WHITE, |t| t.color())
}
#[derive(Component)]
struct HitmarkerPart;
#[derive(Component)]
struct DamageFlash;
#[derive(Component)]
struct VehicleText;
#[derive(Component)]
struct DeathScreen;
#[derive(Component)]
struct DeathText;

/// A red bar around the crosshair pointing towards whoever shot you.
#[derive(Component)]
struct DamageIndicator {
    from: Vec3,
    life: f32,
}

const HITMARKER_SECS: f32 = 0.18;
const INDICATOR_SECS: f32 = 1.4;
const KILL_FEED_SECS: f32 = 6.0;
const ACCENT: Color = Color::srgb(0.35, 0.9, 1.0);

/// A tight drop shadow, so text stays readable over bright sky and terrain without looking doubled
/// (the default 4px offset does).
fn shadow() -> TextShadow {
    TextShadow { offset: Vec2::splat(1.5), color: Color::linear_rgba(0.0, 0.0, 0.0, 0.8) }
}

fn font(size: f32) -> TextFont {
    TextFont { font_size: FontSize::Px(size), ..default() }
}

fn spawn_hud(mut commands: Commands) {
    // Scoreboard (hold Tab): one column per team.
    commands
        .spawn((
            Scoreboard,
            Node {
                position_type: PositionType::Absolute,
                top: percent(14),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
            GlobalZIndex(50),
        ))
        .with_children(|p| {
            p.spawn((
                Node { column_gap: px(28), padding: UiRect::all(px(18)), border_radius: BorderRadius::all(px(8)), ..default() },
                BackgroundColor(Color::srgba(0.03, 0.05, 0.08, 0.95)),
            ))
            .with_children(|board| {
                for team in [Team::Cobalt, Team::Ember] {
                    board.spawn((ScoreColumn(team), Text::new(""), font(15.0), TextColor(team.color())));
                }
            });
        });

    // Full-screen red tint for damage and death. Spawned first so it's drawn underneath the rest.
    commands.spawn((
        DamageFlash,
        Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() },
        BackgroundColor(Color::NONE),
    ));

    // Scope view (marksman rifle, fully aimed): black all round a circle, with a fine crosshair.
    // The circle is a round node with a huge black outline.
    commands
        .spawn((
            ScopeOverlay,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((
                Node { width: vh(88), height: vh(88), border_radius: BorderRadius::MAX, ..default() },
                Outline::new(px(4000), px(0), Color::BLACK),
                BorderColor::all(Color::srgb(0.05, 0.05, 0.05)),
            ))
            .with_children(|lens| {
                let line = Color::srgba(0.0, 0.0, 0.0, 0.85);
                lens.spawn((
                    Node { position_type: PositionType::Absolute, left: percent(0), top: percent(50), width: percent(100), height: px(1), ..default() },
                    BackgroundColor(line),
                ));
                lens.spawn((
                    Node { position_type: PositionType::Absolute, top: percent(0), left: percent(50), width: px(1), height: percent(100), ..default() },
                    BackgroundColor(line),
                ));
                lens.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(50),
                        top: percent(50),
                        width: px(4),
                        height: px(4),
                        margin: UiRect { left: px(-1.5), top: px(-1.5), ..default() },
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                    BackgroundColor(Color::srgb(1.0, 0.25, 0.2)),
                ));
            });
        });

    // Crosshair: a dot, plus four diagonal ticks that flash when you land a hit.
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
            root.spawn((
                CrosshairDot,
                Node { width: px(4), height: px(4), border_radius: BorderRadius::MAX, ..default() },
                BackgroundColor(Color::WHITE),
            ));
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let angle = if x * y > 0.0 { 45.0 } else { -45.0 };
                root.spawn((
                    HitmarkerPart,
                    Node { position_type: PositionType::Absolute, width: px(10), height: px(2), ..default() },
                    UiTransform {
                        translation: Val2::px(x * 9.0, y * 9.0),
                        rotation: Rot2::degrees(angle),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                ));
            }
        });

    // Top left: connection status and controls.
    commands.spawn((
        StatusText,
        Text::new(""),
        font(15.0),
        shadow(),
        Node { position_type: PositionType::Absolute, top: px(12), left: px(12), ..default() },
    ));

    // Top centre: tickets and control points ("COBALT 118   A B C D E   117 EMBER"), your score,
    // and the capture status of the point you're standing on.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(10),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(4),
            ..default()
        })
        .with_children(|col| {
            col.spawn((Text::new(""), font(22.0), shadow())).with_children(|t| {
                t.spawn((BarSpan::Tickets(Team::Cobalt), TextSpan::new(""), font(22.0), TextColor(Team::Cobalt.color())));
                for i in 0..POINT_COUNT {
                    t.spawn((BarSpan::Point(i), TextSpan::new(""), font(24.0), TextColor(NEUTRAL)));
                }
                t.spawn((BarSpan::Tickets(Team::Ember), TextSpan::new(""), font(22.0), TextColor(Team::Ember.color())));
            });
            col.spawn((ScoreText, Text::new(""), font(14.0), TextColor(Color::srgb(0.8, 0.8, 0.8)), shadow()));
            col.spawn((CaptureText, Text::new(""), font(18.0), shadow()));
        });

    // Round over banner.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: percent(22),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((RoundText, Text::new(""), font(40.0), TextLayout::justify(Justify::Center), shadow()));

    // Top right: kill feed, names in team colours.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(12),
            right: px(12),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::End,
            ..default()
        })
        .with_children(|col| {
            for i in 0..FEED_LINES {
                col.spawn((FeedLine(i), Text::new(""), font(15.0), shadow())).with_children(|t| {
                    t.spawn((TextSpan::new(""), font(15.0)));
                    t.spawn((TextSpan::new(""), font(15.0), TextColor(Color::srgb(0.75, 0.75, 0.75))));
                    t.spawn((TextSpan::new(""), font(15.0)));
                });
            }
        });

    // Bottom left: health.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: px(20),
            left: px(20),
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            ..default()
        })
        .with_children(|p| {
            p.spawn((HealthText, Text::new(""), font(34.0), shadow()));
            p.spawn((
                Node { width: px(200), height: px(8), ..default() },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
            ))
            .with_child((
                HealthBar,
                Node { width: percent(100), height: percent(100), ..default() },
                BackgroundColor(ACCENT),
            ));
        });

    // Bottom right: ammo.
    commands
        .spawn((InfantryPanel, Node {
            position_type: PositionType::Absolute,
            bottom: px(20),
            right: px(20),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::End,
            ..default()
        }))
        .with_children(|p| {
            p.spawn((AmmoText, Text::new(""), font(34.0), shadow()));
            p.spawn((ReloadText, Text::new(""), font(15.0), TextColor(ACCENT), shadow()));
            p.spawn((GadgetText, Text::new(""), font(15.0), shadow()));
        });

    // Bottom centre: vehicle prompt, or vehicle status while inside one.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: px(90),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((VehicleText, Text::new(""), font(18.0), TextLayout::justify(Justify::Center), shadow()));

    // Death screen.
    commands
        .spawn((
            DeathScreen,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_child((DeathText, Text::new(""), font(26.0), TextLayout::justify(Justify::Center), shadow()));
}

fn receive_combat_messages(
    mut hits: Query<&mut MessageReceiver<HitConfirmed>, With<Client>>,
    mut damaged: Query<&mut MessageReceiver<Damaged>, With<Client>>,
    mut feed: Query<&mut MessageReceiver<KillFeed>, With<Client>>,
    local: Query<&PlayerId, With<LocalPlayer>>,
    teams: Query<(&PlayerId, &Team, Option<&PlayerName>)>,
    mut hud: ResMut<HudState>,
    mut sfx: MessageWriter<PlaySfx>,
    mut commands: Commands,
) {
    for mut r in &mut hits {
        for hit in r.receive() {
            sfx.write(if hit.kill {
                PlaySfx::local(Sfx::Kill)
            } else {
                PlaySfx::local(Sfx::Hit).speed(if hit.headshot { 1.4 } else { 1.0 })
            });
            hud.hitmarker = HITMARKER_SECS;
            hud.hitmarker_kill = hit.kill;
            hud.hitmarker_headshot = hit.headshot;
        }
    }
    for mut r in &mut damaged {
        for d in r.receive() {
            hud.damage_flash = 1.0;
            sfx.write(PlaySfx::local(Sfx::Hurt).volume(0.8));
            commands.spawn((
                DamageIndicator { from: d.from, life: INDICATOR_SECS },
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: percent(50),
                    width: px(70),
                    height: px(7),
                    margin: UiRect { left: px(-35), top: px(-3.5), ..default() },
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                UiTransform::default(),
                BackgroundColor(Color::NONE),
            ));
        }
    }
    let me = local.single().ok().map(|id| id.0);
    for mut r in &mut feed {
        for k in r.receive() {
            let name = |p: PeerId| {
                let found = teams.iter().find(|(id, ..)| id.0 == p);
                let team = found.map(|(_, t, _)| *t);
                let name = found.and_then(|(.., n)| n).map_or_else(|| unknown_name(p), |n| n.0.clone());
                (if Some(p) == me { "You".to_string() } else { name }, team)
            };
            let how = match k.cause {
                KillCause::Plasma => "[plasma]",
                KillCause::Headshot => "[headshot]",
                KillCause::Roadkill => "[roadkill]",
                KillCause::Explosion => "[vehicle destroyed]",
                KillCause::Grenade => "[grenade]",
                KillCause::Mine => "[mine]",
                KillCause::Shell => "[tank shell]",
                KillCause::Autocannon => "[autocannon]",
                KillCause::Crash => "[crashed]",
            };
            hud.kill_feed.push(FeedEntry { killer: name(k.killer), how, victim: name(k.victim), ttl: KILL_FEED_SECS });
            if Some(k.victim) == me {
                hud.last_killer = (k.killer != k.victim).then(|| name(k.killer).0);
            }
        }
    }
}

fn update_status(
    mut text: Single<&mut Text, With<StatusText>>,
    local: Query<(), With<LocalPlayer>>,
    remotes: Query<(), (With<Interpolated>, With<PlayerId>)>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
) {
    let status = if local.is_empty() {
        "Connecting...".to_string()
    } else {
        format!("Connected | {} other player(s)", remotes.iter().count())
    };
    let hint = if is_mouse_captured(&cursor) {
        "WASD move | Space jump | Shift sprint | LMB fire | R reload | E vehicle | T team | Esc release mouse"
    } else {
        "Click to play"
    };
    text.0 = format!("{status}\n{hint}");
}

type VitalsText<'a> = (&'a mut Text, Has<HealthText>, Has<AmmoText>, Has<ReloadText>, Has<ScoreText>);

fn update_vitals(
    local: Query<(&Health, &Weapon, &Score), With<LocalPlayer>>,
    mut texts: Query<VitalsText, Or<(With<HealthText>, With<AmmoText>, With<ReloadText>, With<ScoreText>)>>,
    mut bar: Single<(&mut Node, &mut BackgroundColor), With<HealthBar>>,
    mut flash: Single<&mut BackgroundColor, (With<DamageFlash>, Without<HealthBar>)>,
    mut hud: ResMut<HudState>,
    time: Res<Time>,
) {
    let Ok((health, weapon, score)) = local.single() else {
        return;
    };
    let low = health.hp <= 30;
    for (mut text, is_health, is_ammo, is_reload, is_score) in &mut texts {
        text.0 = if is_health {
            format!("{}", health.hp)
        } else if is_ammo {
            format!("{} / {}", weapon.ammo, weapon.kind.spec().magazine)
        } else if is_reload {
            if weapon.is_reloading() {
                "RELOADING".into()
            } else if weapon.ammo == 0 {
                "R TO RELOAD".into()
            } else {
                String::new()
            }
        } else if is_score {
            format!("K {}   D {}", score.kills, score.deaths)
        } else {
            continue;
        };
    }
    let (node, color) = &mut *bar;
    node.width = percent(100.0 * health.hp as f32 / MAX_HEALTH as f32);
    color.0 = if low { Color::srgb(1.0, 0.3, 0.25) } else { ACCENT };

    hud.damage_flash = (hud.damage_flash - time.delta_secs() * 3.0).max(0.0);
    let dead_tint = if health.is_alive() { 0.0 } else { 0.35 };
    flash.0 = Color::srgba(0.8, 0.0, 0.0, (hud.damage_flash * 0.3).max(dead_tint));
}

fn update_hitmarker(
    time: Res<Time>,
    mut hud: ResMut<HudState>,
    mut parts: Query<(&mut BackgroundColor, &mut UiTransform), With<HitmarkerPart>>,
) {
    hud.hitmarker = (hud.hitmarker - time.delta_secs()).max(0.0);
    let visible = hud.hitmarker > 0.0;
    let color = if hud.hitmarker_kill { Color::srgb(1.0, 0.25, 0.2) } else { Color::WHITE };
    let scale = if hud.hitmarker_headshot || hud.hitmarker_kill { 1.5 } else { 1.0 };
    for (mut bg, mut transform) in &mut parts {
        bg.0 = if visible { color } else { Color::NONE };
        transform.scale = Vec2::splat(scale);
    }
}

fn update_damage_indicators(
    time: Res<Time>,
    camera: Single<&GlobalTransform, With<FpsCamera>>,
    mut indicators: Query<(Entity, &mut DamageIndicator, &mut UiTransform, &mut BackgroundColor)>,
    mut commands: Commands,
) {
    let cam_pos = camera.translation();
    let (_, cam_rot, _) = camera.to_scale_rotation_translation();
    for (entity, mut ind, mut transform, mut color) in &mut indicators {
        ind.life -= time.delta_secs();
        if ind.life <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        // Direction to the attacker in camera space, flattened. 0 = straight ahead (top of screen),
        // positive = to the right (clockwise).
        let local = cam_rot.inverse() * (ind.from - cam_pos);
        let angle = local.x.atan2(-local.z);
        const RADIUS: f32 = 110.0;
        transform.translation = Val2::px(angle.sin() * RADIUS, -angle.cos() * RADIUS);
        transform.rotation = Rot2::radians(angle);
        color.0 = Color::srgba(1.0, 0.15, 0.1, (ind.life / INDICATOR_SECS).min(1.0) * 0.9);
    }
}

fn update_kill_feed(
    time: Res<Time>,
    mut hud: ResMut<HudState>,
    lines: Query<(&FeedLine, &Children)>,
    mut spans: Query<(&mut TextSpan, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    hud.kill_feed.iter_mut().for_each(|e| e.ttl -= dt);
    hud.kill_feed.retain(|e| e.ttl > 0.0);
    let start = hud.kill_feed.len().saturating_sub(FEED_LINES);
    let shown = &hud.kill_feed[start..];
    for (line, children) in &lines {
        let entry = shown.get(line.0);
        for (i, child) in children.iter().enumerate() {
            let Ok((mut span, mut color)) = spans.get_mut(child) else {
                continue;
            };
            span.0 = match (entry, i) {
                (Some(e), 0) => e.killer.0.clone(),
                (Some(e), 1) => format!("  {}  ", e.how),
                (Some(e), _) => e.victim.0.clone(),
                (None, _) => String::new(),
            };
            match (entry, i) {
                (Some(e), 0) => color.0 = team_color(e.killer.1),
                (Some(e), 2) => color.0 = team_color(e.victim.1),
                _ => {}
            }
        }
    }
}

fn update_conquest_bar(
    matches: Query<&MatchState>,
    cps: Query<(&ControlPoint, &PointState)>,
    mut spans: Query<(&BarSpan, &mut TextSpan, &mut TextColor)>,
) {
    let Ok(m) = matches.single() else {
        return;
    };
    let mut owners = [None; POINT_COUNT];
    for (cp, st) in &cps {
        owners[cp.0 as usize] = st.owner;
    }
    for (which, mut span, mut color) in &mut spans {
        match which {
            BarSpan::Tickets(Team::Cobalt) => span.0 = format!("COBALT {:>3}    ", m.tickets[0]),
            BarSpan::Tickets(Team::Ember) => span.0 = format!("   {:<3} EMBER", m.tickets[1]),
            BarSpan::Point(i) => {
                span.0 = format!(" {} ", points()[*i].name);
                color.0 = owners[*i].map_or(NEUTRAL, |t| t.color());
            }
        }
    }
}

/// "Capturing C  45%" while you're on a point that isn't fully yours.
fn update_capture_text(
    local: Query<(&Position, &Health, &Team), With<LocalPlayer>>,
    cps: Query<(&ControlPoint, &PointState)>,
    mut text: Single<(&mut Text, &mut TextColor), With<CaptureText>>,
) {
    let (text, color) = &mut *text;
    text.0.clear();
    let Ok((pos, health, team)) = local.single() else {
        return;
    };
    if !health.is_alive() {
        return;
    }
    for (cp, st) in &cps {
        let def = cp.def();
        if !in_zone(&def, pos.0) || def.home.is_some() {
            continue;
        }
        let ours = (st.capture * team.sign()).clamp(-1.0, 1.0);
        if st.contested {
            text.0 = format!("{} CONTESTED", def.name);
            color.0 = Color::srgb(1.0, 0.85, 0.3);
        } else if st.owner == Some(*team) && ours >= 1.0 {
            text.0 = format!("{} secured", def.name);
            color.0 = team.color();
        } else if st.owner.is_some_and(|o| o != *team) {
            text.0 = format!("Neutralising {}  {:.0}%", def.name, (1.0 - ours.abs()) * 100.0);
            color.0 = Color::WHITE;
        } else {
            text.0 = format!("Capturing {}  {:.0}%", def.name, ours.max(0.0) * 100.0);
            color.0 = team.color();
        }
    }
}

fn update_round_text(
    matches: Query<&MatchState>,
    local: Query<&Team, With<LocalPlayer>>,
    mut text: Single<(&mut Text, &mut TextColor), With<RoundText>>,
) {
    let (text, color) = &mut *text;
    let Some((winner, m)) = matches.single().ok().and_then(|m| m.winner.map(|w| (w, m))) else {
        text.0.clear();
        return;
    };
    let mine = local.single().ok() == Some(&winner);
    let secs = m.restart_in as f32 / shared::FIXED_TIMESTEP_HZ as f32;
    text.0 = format!(
        "{} WINS\n{}\nNext round in {secs:.0}s",
        winner.name().to_uppercase(),
        if mine { "Victory" } else { "Defeat" }
    );
    color.0 = winner.color();
}

fn update_death_screen(
    local: Query<(&Health, &Team, &Class), With<LocalPlayer>>,
    class_choice: Res<crate::conquest::ClassChoice>,
    cps: Query<(&ControlPoint, &PointState)>,
    choice: Res<crate::conquest::SpawnChoice>,
    hud: Res<HudState>,
    mut screen: Single<&mut Visibility, With<DeathScreen>>,
    mut text: Single<&mut Text, With<DeathText>>,
) {
    let Ok((health, team, class)) = local.single() else {
        return;
    };
    if health.is_alive() {
        **screen = Visibility::Hidden;
        return;
    }
    **screen = Visibility::Inherited;
    let by = hud.last_killer.as_ref().map(|k| format!(" by {k}")).unwrap_or_default();
    let secs = health.respawn_in as f32 / shared::FIXED_TIMESTEP_HZ as f32;
    // The points you can spawn at, with the one you'll get in [brackets].
    let mut owned: Vec<(u8, char)> = cps
        .iter()
        .filter(|(_, st)| st.owner == Some(*team))
        .map(|(cp, _)| (cp.0, cp.def().name))
        .collect();
    owned.sort();
    let home = shared::conquest::home_point(*team) as u8;
    let chosen = owned.iter().find(|(i, _)| choice.0 == i + 1).map_or(home, |(i, _)| *i);
    let options: Vec<String> = owned
        .iter()
        .map(|(i, name)| if *i == chosen { format!("[{} {name}]", i + 1) } else { format!(" {} {name} ", i + 1) })
        .collect();
    text.0 = format!(
        "ELIMINATED{by}\nRespawning in {secs:.1}s\n\nClass:  {}  (Q to change)\nSpawn at:  {}\n(number keys to choose  |  T to switch team)",
        class_choice.0.unwrap_or(*class).name(),
        options.join("  ")
    );
}

type VehicleInfo<'a> = (Entity, &'a Vehicle, &'a av::Position, &'a av::LinearVelocity, &'a VehicleHealth, &'a VehicleWeapon);

fn update_vehicle_text(
    local: Query<(&Position, &Health, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<VehicleInfo>,
    seats: Query<&Seated>,
    mut text: Single<&mut Text, With<VehicleText>>,
) {
    let Ok((pos, health, seated)) = local.single() else {
        return;
    };
    text.0 = if let Some(seated) = seated {
        match vehicles.get(seated.vehicle) {
            Ok((_, kind, vpos, vel, hp, weapon)) => {
                let role = match (kind, seated.seat) {
                    (Vehicle::Buggy, Seat::Driver) => "DRIVER  |  W/S throttle  |  A/D steer  |  Shift boost  |  Space hop".to_string(),
                    (Vehicle::Tank, Seat::Driver) => {
                        let gun = if weapon.cooldown == 0 { "READY".to_string() } else { format!("reloading {:.1}s", weapon.cooldown as f32 / 64.0) };
                        format!("TANK  |  W/S throttle  |  A/D steer  |  mouse aims turret  |  LMB cannon: {gun}")
                    }
                    (Vehicle::Gunship, Seat::Driver) => format!(
                        "PILOT  |  W/S/A/D thrust  |  Space up  |  Shift down  |  mouse steers  |  LMB autocannon  |  alt {:.0}m",
                        vpos.0.y - shared::terrain::height_at(vpos.0)
                    ),
                    (_, Seat::Gunner) => "GUNNER  |  fire at will".to_string(),
                };
                format!(
                    "{role}\nHULL {}%   {:.0} km/h   |   E to get out",
                    (100 * hp.0 as u32) / kind.max_health() as u32,
                    vel.0.length() * 3.6
                )
            }
            Err(_) => String::new(),
        }
    } else if health.is_alive() {
        vehicles
            .iter()
            .filter(|(_, kind, vpos, ..)| {
                let h = kind.half();
                (vpos.0 - pos.0).with_y(0.0).length() < ENTER_RANGE + h.x.max(h.z) * 0.6
            })
            .map(|(e, kind, ..)| {
                let taken = |seat| seats.iter().any(|s| s.vehicle == e && s.seat == seat);
                let name = kind.spec().name.to_lowercase();
                if !taken(Seat::Driver) {
                    format!("E  {} {name}", if kind.is_aircraft() { "fly" } else { "drive" })
                } else if !taken(Seat::Gunner) {
                    format!("E  ride as gunner ({name})")
                } else {
                    format!("The {name} is full")
                }
            })
            .next()
            .unwrap_or_default()
    } else {
        String::new()
    };
}

/// Class, gadget and its status, e.g. "ASSAULT  |  G grenade x2".
fn hide_infantry_hud(
    local: Query<Has<Seated>, With<LocalPlayer>>,
    mut panel: Single<&mut Visibility, With<InfantryPanel>>,
) {
    let seated = local.iter().next().unwrap_or(false);
    panel.set_if_neq(if seated { Visibility::Hidden } else { Visibility::Inherited });
}

fn update_gadget_text(
    local: Query<(&Class, &Gadget), With<LocalPlayer>>,
    choice: Res<crate::conquest::ClassChoice>,
    mut text: Single<&mut Text, With<GadgetText>>,
) {
    let Ok((class, gadget)) = local.single() else {
        return;
    };
    let status = match class {
        Class::Assault => format!("G  grenade x{}", gadget.charges),
        Class::Engineer => format!("G  repair (by a vehicle) / mine x{}", gadget.charges),
        Class::Medic => "G  heal (nearest hurt teammate)".to_string(),
        Class::Recon => {
            let bars = (gadget.fuel as usize * 10).div_ceil(JET_FUEL as usize);
            format!("G  jetpack {}{}  |  RMB zoom", "|".repeat(bars), ".".repeat(10 - bars))
        }
    };
    let next = match choice.0 {
        Some(c) if c != *class => format!("\nnext life: {} (Q)", c.name()),
        _ => String::new(),
    };
    text.0 = format!("{}  |  {status}{next}", class.name().to_uppercase());
}

#[derive(Component)]
struct Scoreboard;

/// One team's column on the scoreboard: a header, then a line per player (as text spans).
#[derive(Component)]
struct ScoreColumn(Team);

const SCOREBOARD_REFRESH_SECS: f32 = 0.25;

fn update_scoreboard(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut board: Single<&mut Visibility, With<Scoreboard>>,
    players: Query<(&Team, &Score, &Health, Option<&PlayerName>, Option<&Class>, Has<LocalPlayer>), With<PlayerId>>,
    matches: Query<&MatchState>,
    mut columns: Query<(Entity, &ScoreColumn, &mut Text)>,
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
    for (column, ScoreColumn(team), mut header) in &mut columns {
        let mut rows: Vec<_> = players.iter().filter(|(t, ..)| *t == team).collect();
        // Most kills first, then fewest deaths.
        rows.sort_by_key(|(_, score, ..)| (core::cmp::Reverse(score.kills), score.deaths));
        header.0 = format!(
            "{:<16} {:>4} tickets\n\n{:<17}{:<10}{:>3} {:>3}\n",
            team.name().to_uppercase(),
            tickets[team.index()],
            "NAME",
            "CLASS",
            "K",
            "D"
        );
        commands.entity(column).despawn_related::<Children>();
        commands.entity(column).with_children(|spans| {
            for (_, score, health, name, class, me) in rows {
                let name = name.map_or("?", |n| n.0.as_str());
                let class = class.map_or("", |c| c.name());
                let line = format!("{name:<17}{class:<10}{:>3} {:>3}\n", score.kills, score.deaths);
                let color = if me {
                    ACCENT
                } else if health.is_alive() {
                    Color::WHITE
                } else {
                    Color::srgb(0.5, 0.5, 0.5)
                };
                spans.spawn((TextSpan::new(line), font(15.0), TextColor(color)));
            }
        });
    }
}

#[derive(Component)]
struct CrosshairDot;

#[derive(Component)]
struct ScopeOverlay;

/// Aiming down the sights: the crosshair dot becomes the sight's glowing dot; a scope shows the
/// scope view.
fn update_sights(
    aim: Res<crate::player::Aim>,
    local: Query<&Weapon, With<LocalPlayer>>,
    mut dot: Single<(&mut BackgroundColor, &mut Node, &mut Visibility), With<CrosshairDot>>,
    mut scope: Single<&mut Visibility, (With<ScopeOverlay>, Without<CrosshairDot>)>,
) {
    let kind = local.single().map_or(shared::weapon::WeaponKind::Rifle, |w| w.kind);
    let scoped = crate::models::has_scope(kind) && aim.0 > 0.85;
    scope.set_if_neq(if scoped { Visibility::Inherited } else { Visibility::Hidden });
    let (color, node, visibility) = &mut *dot;
    visibility.set_if_neq(if scoped { Visibility::Hidden } else { Visibility::Inherited });
    let a = aim.eased();
    color.0 = Color::WHITE.mix(&Color::srgb(0.3, 1.0, 1.0), a);
    let size = 4.0 + 1.0 * a;
    node.width = px(size);
    node.height = px(size);
}

//! Heads-up display: crosshair and hit marker, health, ammo, score, kill feed, the direction you're
//! being shot from, and the death screen. The look (font, colours, plates, bars) is in `style`;
//! the bigger panels have their own modules.

mod announce;
mod conquest;
mod gunsight;
mod lockon;
mod markers;
mod minimap;
pub(crate) mod pings;
mod results;
mod reticle;
mod score;
mod screens;
mod style;
mod vehicle;
mod vitals;
mod weapon;

pub use style::font as hud_font;
use style::{bold, shadow};

use crate::player::{FpsCamera, LocalPlayer};
use crate::sound::{PlaySfx, Sfx};
use bevy::prelude::*;
use lightyear::prelude::*;
use shared::conquest::Team;
use shared::protocol::*;
use shared::weapon::ShotKind;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudState>()
            .add_plugins((
                style::StylePlugin,
                vitals::VitalsPlugin,
                weapon::WeaponPlugin,
                vehicle::VehicleHudPlugin,
                reticle::ReticlePlugin,
                gunsight::GunsightPlugin,
                lockon::LockOnHudPlugin,
                conquest::ConquestHudPlugin,
                screens::ScreensPlugin,
                markers::MarkersPlugin,
                minimap::MinimapPlugin,
                pings::PingsPlugin,
                (score::ScoreHudPlugin, announce::AnnouncePlugin, results::ResultsPlugin),
            ))
            .add_systems(OnEnter(crate::GameState::Playing), spawn_hud)
            .add_systems(
                Update,
                (
                    receive_combat_messages,
                    (decay_damage_flash, update_hitmarker, update_damage_indicators, update_sights, update_breath),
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
pub(crate) struct HudState {
    /// Seconds left on the hit marker.
    hitmarker: f32,
    hitmarker_kill: bool,
    hitmarker_headshot: bool,
    /// Red screen flash when you take damage, 0..1.
    pub(crate) damage_flash: f32,
    kill_feed: Vec<FeedEntry>,
    /// Your last death.
    death: Option<Death>,
}

/// How you died, for the death screen.
struct Death {
    /// Whoever did it, if somebody else did.
    by: Option<Killer>,
    how: &'static str,
    headshot: bool,
}

struct Killer {
    name: String,
    team: Option<Team>,
    class: Option<shared::classes::Class>,
    metres: f32,
    hp: u16,
}

/// What did it, for the death screen: the gun if we know it, else the cause.
fn weapon_name(cause: KillCause, shot: Option<ShotKind>) -> &'static str {
    let gun = match (cause, shot) {
        (KillCause::Roadkill, _) => return "run over",
        (KillCause::Charge, _) => return "demolition charge",
        (KillCause::Crash, _) => return "crashed",
        (KillCause::Drowned, _) => return "drowned",
        (KillCause::Explosion, _) => return "vehicle destroyed",
        (_, Some(shot)) => shot,
        (KillCause::Grenade, None) => return "grenade",
        (KillCause::Shell, None) => return "tank shell",
        (KillCause::Rocket, None) => return "rocket",
        (_, None) => return "blast",
    };
    match gun {
        ShotKind::Rifle => "plasma rifle",
        ShotKind::Carbine => "carbine",
        ShotKind::Marksman => "marksman rifle",
        ShotKind::Smg => "SMG",
        ShotKind::Shell => "tank shell",
        ShotKind::Autocannon => "gunship cannon",
        ShotKind::Rocket => "guided rocket",
        ShotKind::Missile => "homing missile",
        ShotKind::WingMissile => "gunship missile",
        ShotKind::Pulse => "Wasp gun",
        ShotKind::Grenade => "grenade launcher",
        ShotKind::Coax => "tank machine gun",
        ShotKind::Mounted => "buggy gun",
    }
}

struct FeedEntry {
    killer: (String, Option<Team>),
    how: &'static str,
    victim: (String, Option<Team>),
    ttl: f32,
}

#[derive(Component)]
struct HitmarkerPart;

/// A red bar around the crosshair pointing towards whoever shot you.
#[derive(Component)]
struct DamageIndicator {
    from: Vec3,
    life: f32,
}

const HITMARKER_SECS: f32 = 0.18;
const INDICATOR_SECS: f32 = 1.4;
const KILL_FEED_SECS: f32 = 6.0;

fn spawn_hud(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    // Full-screen red for damage, low health and death (first, so it's underneath), and the
    // health panel.
    vitals::spawn(&mut commands);
    markers::spawn(&mut commands);
    pings::spawn(&mut commands);
    minimap::spawn(&mut commands, &mut images);
    weapon::spawn(&mut commands);
    vehicle::spawn(&mut commands);
    reticle::spawn(&mut commands);
    gunsight::spawn(&mut commands);
    lockon::spawn(&mut commands);
    conquest::spawn(&mut commands);
    screens::spawn(&mut commands);
    score::spawn(&mut commands);
    announce::spawn(&mut commands);
    results::spawn(&mut commands);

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

    // Breath: shown while you're out of your depth.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: percent(58),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((BreathText, Text::new(""), bold(20.0), TextLayout::justify(Justify::Center), shadow()));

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
}

fn receive_combat_messages(
    mut hits: Query<&mut MessageReceiver<HitConfirmed>, With<Client>>,
    mut damaged: Query<&mut MessageReceiver<Damaged>, With<Client>>,
    mut feed: Query<&mut MessageReceiver<KillFeed>, With<Client>>,
    local: Query<(&PlayerId, &Position), With<LocalPlayer>>,
    teams: Query<(&PlayerId, &Team, Option<&PlayerName>, Option<&shared::classes::Class>)>,
    mut last_death: ResMut<crate::story::LastDeath>,
    mut hud: ResMut<HudState>,
    mut sfx: MessageWriter<PlaySfx>,
    mut shake: Option<ResMut<crate::player::Shake>>,
    mut kill_shots: Option<ResMut<crate::soldier::KillShots>>,
    time: Res<Time>,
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
            if let Some(shake) = &mut shake {
                shake.add(0.45);
            }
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
    let me = local.single().ok().map(|(id, _)| id.0);
    for mut r in &mut feed {
        for k in r.receive() {
            if let Some(shots) = &mut kill_shots {
                shots.note(k.victim, k.from, time.elapsed_secs());
            }
            let name = |p: PeerId| {
                let found = teams.iter().find(|(id, ..)| id.0 == p);
                let team = found.map(|(_, t, ..)| *t);
                let name = found.and_then(|(_, _, n, _)| n).map_or_else(|| unknown_name(p), |n| n.0.clone());
                (if Some(p) == me { "You".to_string() } else { name }, team)
            };
            let how = match k.cause {
                KillCause::Plasma => "[plasma]",
                KillCause::Headshot => "[headshot]",
                KillCause::Roadkill => "[roadkill]",
                KillCause::Explosion => "[vehicle destroyed]",
                KillCause::Grenade => "[grenade]",
                KillCause::Charge => "[charge]",
                KillCause::Shell => "[tank shell]",
                KillCause::Autocannon => "[autocannon]",
                KillCause::Crash => "[crashed]",
                KillCause::Drowned => "[drowned]",
                KillCause::Rocket => "[rocket]",
                KillCause::Pulse => "[wasp gun]",
            };
            hud.kill_feed.push(FeedEntry { killer: name(k.killer), how, victim: name(k.victim), ttl: KILL_FEED_SECS });
            if Some(k.victim) == me {
                let other = k.killer != k.victim;
                let mine = local.single().map_or(k.killer_at, |(_, p)| p.0);
                *last_death = crate::story::LastDeath { when: time.elapsed_secs(), killer_at: other.then_some(k.killer_at) };
                let (who, team) = name(k.killer);
                hud.death = Some(Death {
                    by: other.then(|| Killer {
                        name: who,
                        team,
                        class: teams.iter().find(|(id, ..)| id.0 == k.killer).and_then(|(.., c)| c.copied()),
                        metres: k.killer_at.distance(mine),
                        hp: k.killer_hp,
                    }),
                    how: weapon_name(k.cause, k.shot),
                    headshot: k.cause == KillCause::Headshot,
                });
            }
        }
    }
}

fn decay_damage_flash(mut hud: ResMut<HudState>, time: Res<Time>) {
    hud.damage_flash = (hud.damage_flash - time.delta_secs() * 3.0).max(0.0);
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

#[derive(Component)]
struct CrosshairDot;

#[derive(Component)]
struct ScopeOverlay;

/// Aiming down the sights: the crosshair dot becomes the sight's glowing dot; a scope shows the
/// scope view.
fn update_sights(
    aim: Res<crate::player::Aim>,
    sight: Res<crate::player::GunSight>,
    local: Query<&Weapon, With<LocalPlayer>>,
    mut dot: Single<(&mut BackgroundColor, &mut Node, &mut Visibility), With<CrosshairDot>>,
    mut scope: Single<&mut Visibility, (With<ScopeOverlay>, Without<CrosshairDot>)>,
) {
    let kind = local.single().map_or(shared::weapon::WeaponKind::Rifle, |w| w.kind);
    // (Flying the gunship, right mouse is its sight, which has its own cross: see `gunsight`.)
    let gunsight = sight.0 && aim.0 > 0.6;
    let scoped = !sight.0 && crate::models::has_scope(kind) && aim.0 > 0.85;
    scope.set_if_neq(if scoped { Visibility::Inherited } else { Visibility::Hidden });
    let (color, node, visibility) = &mut *dot;
    visibility.set_if_neq(if scoped || gunsight { Visibility::Hidden } else { Visibility::Inherited });
    let a = aim.eased();
    color.0 = Color::WHITE.mix(&Color::srgb(0.3, 1.0, 1.0), a);
    let size = 4.0 + 1.0 * a;
    node.width = px(size);
    node.height = px(size);
}

#[derive(Component)]
struct BreathText;

fn update_breath(
    local: Query<(&Breath, &Position, &Health), With<LocalPlayer>>,
    mut text: Single<(&mut Text, &mut TextColor), With<BreathText>>,
) {
    let (text, color) = &mut *text;
    let Ok((breath, pos, health)) = local.single() else {
        text.0.clear();
        return;
    };
    let swimming = health.is_alive() && shared::terrain::is_swimming(pos.0);
    if !swimming {
        text.0.clear();
        return;
    }
    let secs = breath.0 as f32 / shared::FIXED_TIMESTEP_HZ as f32;
    text.0 = format!("OUT OF YOUR DEPTH: GET OUT!  {secs:.1}s of air");
    color.0 = if secs < 2.5 { Color::srgb(1.0, 0.3, 0.25) } else { Color::srgb(0.6, 0.85, 1.0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every HUD system's queries must be compatible (two mutable queries that can match the same
    /// entity are a panic, but only when the system is first built, i.e. at startup). Build them
    /// all here so a conflict fails a test rather than the game.
    #[test]
    fn hud_systems_have_no_conflicting_queries() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin, bevy::asset::AssetPlugin::default()))
            .init_state::<crate::GameState>()
            .add_plugins(HudPlugin);
        let labels: Vec<_> = app.world().resource::<Schedules>().iter().map(|(_, schedule)| schedule.label()).collect();
        for label in labels {
            app.world_mut().schedule_scope(label, |world, schedule| schedule.initialize(world).unwrap());
        }
    }
}

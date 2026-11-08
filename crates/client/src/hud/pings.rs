//! Pings (Z or the middle mouse button): mark what's under your crosshair for your team.
//!
//! - An enemy soldier or vehicle near your aim (and in sight): spotted. The marker follows them.
//! - A control point: "ATTACK B" (or "DEFEND B" if your team holds it).
//! - Anywhere else: "HERE".
//!
//! The server passes it on to your teammates (and back to you); bots spot the enemies they fight
//! too. Markers float over the target with who pinged and how far it is, and show on the minimap.

use super::style::*;
use crate::player::{FpsCamera, LocalLook, LocalPlayer, is_mouse_captured};
use avian3d::prelude as av;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::*;
use shared::conquest::{ControlPoint, PointState, Team, points};
use shared::protocol::*;
use shared::vehicle::{Seat, Seated, Vehicle};
use shared::weapon::{level_hit, look_direction};

/// Marker nodes to keep (the most pings shown at once).
const MARKERS: usize = 12;

pub struct PingsPlugin;

impl Plugin for PingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActivePings>()
            .init_resource::<RecentShots>()
            .add_systems(
                Update,
                (send_ping, receive_pings, follow_pings).chain().run_if(in_state(crate::GameState::Playing)),
            )
            .add_systems(PostUpdate, place_markers.after(TransformSystems::Propagate).run_if(in_state(crate::GameState::Playing)));
    }
}

/// What a ping is stuck to.
#[derive(Clone, Copy, PartialEq)]
pub enum Follow {
    /// A place.
    Place,
    /// A soldier (by peer, as entities differ between server and client).
    Player(PeerId),
    /// A vehicle (this client's entity).
    Vehicle(Entity),
}

pub struct ActivePing {
    pub from: String,
    pub kind: PingKind,
    pub at: Vec3,
    pub follow: Follow,
    pub age: f32,
}

/// Pings on show, newest last.
#[derive(Resource, Default)]
pub struct ActivePings(pub Vec<ActivePing>);

/// Enemies heard firing lately: (shooter, where, seconds ago). Shown on the minimap. Filled in by
/// `combat.rs` (which reads the shot messages).
#[derive(Resource, Default)]
pub struct RecentShots(pub Vec<(PeerId, Vec3, f32)>);

/// How long someone shows on the minimap after firing.
pub const SHOT_SHOW_SECS: f32 = 2.5;

#[derive(Component)]
struct Marker(usize);
#[derive(Component)]
struct MarkerIcon(usize);
#[derive(Component)]
struct MarkerLabel(usize);
#[derive(Component)]
struct MarkerSub(usize);

pub fn spawn(commands: &mut Commands) {
    for i in 0..MARKERS {
        commands
            .spawn((
                Marker(i),
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    width: px(140),
                    margin: UiRect::left(px(-70)),
                    ..default()
                },
                UiTransform::default(),
                Visibility::Hidden,
            ))
            .with_children(|m| {
                m.spawn((MarkerLabel(i), Text::new(""), bold(14.0), TextColor(TEXT), shadow()));
                m.spawn((
                    MarkerIcon(i),
                    Node { width: px(14), height: px(14), border: UiRect::all(px(2)), margin: UiRect::vertical(px(3)), ..default() },
                    UiTransform { rotation: Rot2::degrees(45.0), ..default() },
                    BorderColor::all(WARN),
                    BackgroundColor(WARN.with_alpha(0.35)),
                ));
                m.spawn((MarkerSub(i), Text::new(""), light(12.0), TextColor(MUTED), shadow()));
            });
    }
}

/// The colour for a kind of ping.
pub fn ping_color(kind: PingKind) -> Color {
    match kind {
        PingKind::Enemy | PingKind::Vehicle(_) => DANGER,
        PingKind::Attack(_) => WARN,
        PingKind::Defend(_) => ACCENT,
        PingKind::Here => Color::srgb(1.0, 0.92, 0.35),
    }
}

type Soldier<'a> = (&'a PlayerId, &'a Position, &'a Team, &'a Health, Option<&'a Seated>);

/// Z / middle mouse: work out what's under the crosshair and ask the server to ping it.
fn send_ping(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    camera: Query<&GlobalTransform, With<FpsCamera>>,
    look: Res<LocalLook>,
    local: Query<(&Team, &Health), With<LocalPlayer>>,
    soldiers: Query<Soldier, Without<LocalPlayer>>,
    vehicles: Query<(Entity, &Vehicle, &av::Position)>,
    seats: Query<(&Seated, &PlayerId, &Team)>,
    cps: Query<(&ControlPoint, &PointState)>,
    rubble: Query<&shared::level::Rubble>,
    mut senders: Query<&mut MessageSender<PingRequest>, (With<Client>, With<Connected>)>,
) {
    let pressed = keys.just_pressed(KeyCode::KeyZ) || mouse.just_pressed(MouseButton::Middle);
    if !pressed || !is_mouse_captured(&cursor) {
        return;
    }
    let (Ok(cam), Ok((my_team, health))) = (camera.single(), local.single()) else {
        return;
    };
    if !health.is_alive() {
        return;
    }
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let eye = cam.translation();
    let dir = look_direction(&look.0);
    let in_sight = |at: Vec3| level_hit(eye, at, rubble).is_none();
    // How far off the aim something is, in radians.
    let off_aim = |at: Vec3| dir.angle_between(at - eye);

    // An enemy soldier on foot close to the aim.
    let soldier = soldiers
        .iter()
        .filter(|(_, pos, team, h, seated)| *team != my_team && h.is_alive() && seated.is_none() && pos.0.distance(eye) < 250.0)
        .map(|(id, pos, ..)| (id.0, pos.0 + Vec3::Y * 1.1))
        .filter(|(_, body)| off_aim(*body) < (1.2 / body.distance(eye)).atan().max(0.04) && in_sight(*body))
        .min_by(|a, b| off_aim(a.1).total_cmp(&off_aim(b.1)));
    // A vehicle with enemies aboard close to the aim.
    let crewed_by_enemy = |v: Entity| seats.iter().any(|(s, _, t)| s.vehicle == v && t != my_team);
    let vehicle = vehicles
        .iter()
        .filter(|(e, _, pos)| crewed_by_enemy(*e) && pos.0.distance(eye) < 300.0)
        .filter(|(_, kind, pos)| off_aim(pos.0) < (kind.half().max_element() / pos.0.distance(eye)).atan() + 0.03 && in_sight(pos.0 + Vec3::Y))
        .min_by(|a, b| off_aim(a.2.0).total_cmp(&off_aim(b.2.0)));

    let (kind, at, target) = if let Some((e, kind, pos)) = vehicle
        && soldier.is_none_or(|(_, body)| off_aim(pos.0) < off_aim(body))
    {
        let driver = seats.iter().find(|(s, ..)| s.vehicle == e && s.seat == Seat::Driver).map(|(_, id, _)| id.0);
        (PingKind::Vehicle(*kind), pos.0, driver)
    } else if let Some((peer, body)) = soldier {
        (PingKind::Enemy, body, Some(peer))
    } else {
        // A place: where the aim meets the ground (or a wall); nothing if it's the sky.
        let far = eye + dir * 400.0;
        let Some(t) = level_hit(eye, far, rubble) else {
            return;
        };
        let at = eye.lerp(far, t);
        let near_point = cps.iter().find(|(cp, _)| {
            let def = cp.def();
            (at - def.pos).with_y(0.0).length() < def.radius * 1.6 && def.home.is_none()
        });
        match near_point {
            Some((cp, st)) if st.owner == Some(*my_team) => (PingKind::Defend(cp.0), points()[cp.0 as usize].pos, None),
            Some((cp, _)) => (PingKind::Attack(cp.0), points()[cp.0 as usize].pos, None),
            None => (PingKind::Here, at, None),
        }
    };
    for mut sender in &mut senders {
        sender.send::<ReliableChannel>(PingRequest { kind, at, target });
    }
}

fn receive_pings(
    mut receivers: Query<&mut MessageReceiver<PingPlaced>, With<Client>>,
    names: Query<(&PlayerId, Option<&PlayerName>)>,
    local: Query<&PlayerId, With<LocalPlayer>>,
    vehicles: Query<(Entity, &Vehicle, &av::Position)>,
    mut pings: ResMut<ActivePings>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
) {
    let me = local.single().ok().map(|id| id.0);
    for mut r in &mut receivers {
        for p in r.receive() {
            let from = if Some(p.from) == me {
                "you".to_string()
            } else {
                names.iter().find(|(id, _)| id.0 == p.from).and_then(|(_, n)| n).map_or("?".into(), |n| n.0.clone())
            };
            let follow = match p.kind {
                PingKind::Vehicle(kind) => vehicles
                    .iter()
                    .filter(|(_, k, pos)| **k == kind && pos.0.distance(p.at) < 15.0)
                    .min_by(|a, b| a.2.0.distance(p.at).total_cmp(&b.2.0.distance(p.at)))
                    .map_or(Follow::Place, |(e, ..)| Follow::Vehicle(e)),
                PingKind::Enemy => p.target.map_or(Follow::Place, Follow::Player),
                _ => Follow::Place,
            };
            // A newer ping of the same thing (or the same player's place ping) replaces the old.
            pings.0.retain(|old| !(old.follow == follow && follow != Follow::Place) && !(old.from == from && !old.kind.is_spot() && !p.kind.is_spot()));
            pings.0.push(ActivePing { from, kind: p.kind, at: p.at, follow, age: 0.0 });
            while pings.0.len() > MARKERS {
                pings.0.remove(0);
            }
            sfx.write(crate::sound::PlaySfx::local(crate::sound::Sfx::Ping).volume(0.5));
        }
    }
}

/// Spotted soldiers and vehicles carry their markers along; old pings go.
fn follow_pings(
    time: Res<Time>,
    soldiers: Query<(&PlayerId, &Position, &Health)>,
    vehicles: Query<&av::Position, With<Vehicle>>,
    mut pings: ResMut<ActivePings>,
    mut shots: ResMut<RecentShots>,
) {
    let dt = time.delta_secs();
    for p in &mut pings.0 {
        p.age += dt;
        match p.follow {
            Follow::Player(peer) => match soldiers.iter().find(|(id, ..)| id.0 == peer) {
                Some((_, pos, h)) if h.is_alive() => p.at = pos.0 + Vec3::Y * 1.1,
                // Dead: the spot is over.
                _ => p.age = p.age.max(p.kind.secs()),
            },
            Follow::Vehicle(e) => match vehicles.get(e) {
                Ok(pos) => p.at = pos.0,
                Err(_) => p.age = p.age.max(p.kind.secs()),
            },
            Follow::Place => {}
        }
    }
    pings.0.retain(|p| p.age < p.kind.secs());
    shots.0.iter_mut().for_each(|s| s.2 += dt);
    shots.0.retain(|s| s.2 < SHOT_SHOW_SECS);
}

fn place_markers(
    camera: Query<(&Camera, &GlobalTransform), With<FpsCamera>>,
    pings: Res<ActivePings>,
    scale: Res<UiScale>,
    mut markers: Query<(&Marker, &mut Node, &mut Visibility, &mut UiTransform)>,
    mut icons: Query<(&MarkerIcon, &mut BorderColor, &mut BackgroundColor)>,
    mut texts: ParamSet<(Query<(&MarkerLabel, &mut Text, &mut TextColor)>, Query<(&MarkerSub, &mut Text, &mut TextColor)>)>,
) {
    let Ok((camera, cam_tf)) = camera.single() else {
        return;
    };
    let eye = cam_tf.translation();
    // (screen position, opacity, pop) per marker slot.
    let shown: Vec<Option<(Vec2, f32, f32)>> = (0..MARKERS)
        .map(|i| {
            let p = pings.0.get(i)?;
            let at = camera.world_to_viewport(cam_tf, p.at + Vec3::Y * if p.kind.is_spot() { 1.4 } else { 2.5 }).ok()?;
            let fade = ((p.kind.secs() - p.age) / 1.0).clamp(0.0, 1.0);
            let pop = 1.0 + 0.6 * (1.0 - p.age / 0.25).clamp(0.0, 1.0);
            Some((at / scale.0, fade, pop))
        })
        .collect();
    for (m, mut node, mut vis, mut tf) in &mut markers {
        match shown[m.0] {
            Some((at, _, pop)) => {
                node.left = px(at.x);
                node.top = px(at.y - 40.0);
                tf.scale = Vec2::splat(pop);
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
    for (icon, mut border, mut bg) in &mut icons {
        if let (Some(p), Some((_, fade, _))) = (pings.0.get(icon.0), shown[icon.0]) {
            let c = ping_color(p.kind);
            *border = BorderColor::all(c.with_alpha(fade));
            bg.0 = c.with_alpha(0.35 * fade);
        }
    }
    for (label, mut text, mut color) in &mut texts.p0() {
        if let (Some(p), Some((_, fade, _))) = (pings.0.get(label.0), shown[label.0]) {
            text.0 = p.kind.label();
            color.0 = ping_color(p.kind).with_alpha(fade);
        }
    }
    for (sub, mut text, mut color) in &mut texts.p1() {
        if let (Some(p), Some((_, fade, _))) = (pings.0.get(sub.0), shown[sub.0]) {
            text.0 = format!("{}  {:.0}m", p.from, p.at.distance(eye));
            color.0 = MUTED.with_alpha(0.8 * fade);
        }
    }
}

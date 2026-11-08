//! Lock-on and flares (see `shared::lockon`), from both ends:
//!
//! - with the launcher: a box over the aircraft you're locking onto that closes in as the lock
//!   builds (amber), then turns red and flashes when it's locked, with the seeker's beeps;
//! - flying an aircraft: "LOCK WARNING" when someone's locking onto you and "MISSILE" when one's
//!   coming (with alarms), and how soon your flares are ready.

use super::style::*;
use crate::player::{FpsCamera, LocalPlayer};
use crate::sound::{PlaySfx, Sfx};
use avian3d::prelude as av;
use bevy::prelude::*;
use shared::lockon::{Flares, LockOn, MissileMarker};
use shared::protocol::Health;
use shared::vehicle::{Seat, Seated, Vehicle};

#[derive(Component)]
struct LockBox;

#[derive(Component)]
struct LockLabel;

#[derive(Component)]
struct AaWarning;

#[derive(Component)]
struct FlareStatus;

pub struct LockOnHudPlugin;

impl Plugin for LockOnHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_lock_box, update_pilot_warnings).run_if(in_state(crate::GameState::Playing)));
    }
}

pub fn spawn(commands: &mut Commands) {
    // The lock box: a square outline, moved over the target (centred on it with negative margins).
    commands
        .spawn((
            LockBox,
            Node {
                position_type: PositionType::Absolute,
                width: px(60),
                height: px(60),
                border: UiRect::all(px(2)),
                ..default()
            },
            BorderColor::all(WARN),
            Visibility::Hidden,
        ))
        .with_child((
            LockLabel,
            Node { position_type: PositionType::Absolute, top: percent(100), left: px(-40), width: px(140), margin: UiRect::top(px(4)), ..default() },
            Text::new(""),
            bold(14.0),
            TextColor(WARN),
            TextLayout::justify(Justify::Center),
            shadow(),
        ));
    // The pilot's warnings and flare readiness, above the crosshair (and inside the top of the
    // gunship's sight, clear of its heading tape).
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: percent(26),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(2),
            ..default()
        })
        .with_children(|col| {
            col.spawn((AaWarning, Text::new(""), bold(26.0), TextColor(DANGER), shadow()));
            col.spawn((FlareStatus, Text::new(""), bold(15.0), TextColor(MUTED), shadow()));
        });
}

/// With the launcher: the box over whatever you're locking onto, and the seeker's beeps.
#[allow(clippy::type_complexity)]
fn update_lock_box(
    local: Query<(&LockOn, &Health), With<LocalPlayer>>,
    vehicles: Query<&av::Position, With<Vehicle>>,
    camera: Query<(&Camera, &GlobalTransform), With<FpsCamera>>,
    scale: Res<UiScale>,
    time: Res<Time>,
    mut beep_in: Local<f32>,
    mut sfx: MessageWriter<PlaySfx>,
    mut lock_box: Single<(&mut Node, &mut BorderColor, &mut Visibility), With<LockBox>>,
    mut label: Single<(&mut Text, &mut TextColor), With<LockLabel>>,
) {
    let (node, border, vis) = &mut *lock_box;
    let target = local
        .single()
        .ok()
        .filter(|(_, h)| h.is_alive())
        .and_then(|(l, _)| l.target.and_then(|t| vehicles.get(t).ok()).map(|p| (*l, p.0)));
    let on_screen = target.and_then(|(l, at)| {
        let (cam, tf) = camera.single().ok()?;
        cam.world_to_viewport(tf, at).ok().map(|p| (l, p / scale.0))
    });
    let Some((lock, at)) = on_screen else {
        vis.set_if_neq(Visibility::Hidden);
        *beep_in = 0.0;
        return;
    };
    vis.set_if_neq(Visibility::Inherited);
    let locked = lock.locked();
    // Closes in as the lock builds.
    let size = 80.0 - 44.0 * lock.fraction();
    node.width = px(size);
    node.height = px(size);
    node.left = px(at.x - size / 2.0);
    node.top = px(at.y - size / 2.0);
    let flash = (time.elapsed_secs() * 10.0).sin() > 0.0;
    let color = if !locked {
        WARN
    } else if flash {
        DANGER
    } else {
        DANGER.with_alpha(0.5)
    };
    **border = BorderColor::all(color);
    let (text, text_color) = &mut *label;
    let msg = if locked { "LOCKED" } else { "LOCKING" };
    if text.0 != msg {
        text.0 = msg.into();
    }
    text_color.0 = color;
    // The seeker: slow beeps while it builds, fast once locked.
    *beep_in -= time.delta_secs();
    if *beep_in <= 0.0 {
        *beep_in = if locked { 0.08 } else { 0.3 - 0.15 * lock.fraction() };
        sfx.write(PlaySfx::local(Sfx::LockTone).speed(if locked { 1.2 } else { 1.0 }));
    }
}

/// Flying an aircraft: lock and missile warnings (with alarms), and the flares.
#[allow(clippy::type_complexity)]
fn update_pilot_warnings(
    local: Query<(&Seated, &Health), With<LocalPlayer>>,
    aircraft: Query<(&Vehicle, &Flares)>,
    locks: Query<&LockOn>,
    missiles: Query<&MissileMarker>,
    time: Res<Time>,
    mut alarm_in: Local<f32>,
    mut sfx: MessageWriter<PlaySfx>,
    mut texts: ParamSet<(Single<(&mut Text, &mut TextColor), With<AaWarning>>, Single<(&mut Text, &mut TextColor), With<FlareStatus>>)>,
) {
    let flying = local
        .single()
        .ok()
        .filter(|(s, h)| h.is_alive() && s.seat == Seat::Driver)
        .and_then(|(s, _)| aircraft.get(s.vehicle).ok().map(|(_, f)| (s.vehicle, *f)));
    let Some((mine, flares)) = flying else {
        texts.p0().0.0.clear();
        texts.p1().0.0.clear();
        *alarm_in = 0.0;
        return;
    };
    let missile = missiles.iter().any(|m| m.target == mine);
    let locking = locks.iter().any(|l| l.target == Some(mine));
    let flash = (time.elapsed_secs() * 8.0).sin() > 0.0;
    let (msg, color, every) = if missile {
        ("MISSILE INCOMING", if flash { DANGER } else { DANGER.with_alpha(0.4) }, Some(0.18))
    } else if locking {
        ("LOCK WARNING", WARN, Some(0.5))
    } else {
        ("", TEXT, None)
    };
    {
        let mut w = texts.p0();
        if w.0.0 != msg {
            w.0.0 = msg.into();
        }
        w.1.0 = color;
    }
    match every {
        Some(every) => {
            *alarm_in -= time.delta_secs();
            if *alarm_in <= 0.0 {
                *alarm_in = every;
                sfx.write(PlaySfx::local(Sfx::LockWarning));
            }
        }
        None => *alarm_in = 0.0,
    }
    let (status, c) = if flares.burning > 0 {
        ("FLARES OUT".to_string(), ACCENT)
    } else if flares.ready() {
        ("[X] FLARES READY".to_string(), if missile || locking { ACCENT } else { MUTED })
    } else {
        (format!("FLARES {:.0}s", (flares.cooldown as f32 / shared::FIXED_TIMESTEP_HZ as f32).ceil()), MUTED)
    };
    let mut f = texts.p1();
    if f.0.0 != status {
        f.0.0 = status;
    }
    f.1.0 = c;
}

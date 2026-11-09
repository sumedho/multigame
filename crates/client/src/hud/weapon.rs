//! Bottom right: your weapon. The magazine count (big) and spare rounds, a pip per spare
//! magazine, a reload bar, and your gadget (grenades / charges as icons that dim when used,
//! the jetpack's fuel, or what the medic's G does). Hidden in a vehicle (the vehicle panel
//! replaces it). Under the crosshair: RELOADING / LOW AMMO / NO AMMO, when it matters.

use super::style::*;
use crate::player::LocalPlayer;
use bevy::prelude::*;
use shared::classes::{CHARGES, Class, GADGET_COOLDOWN, GRENADES, Gadget, JET_FUEL};
use shared::protocol::*;
use shared::vehicle::Seated;

/// Most spare magazines any weapon carries (pips to spawn).
const MAX_PIPS: usize = 5;
/// Gadget icons to spawn (the most charges / grenades anyone carries).
const MAX_SLOTS: usize = 3;

#[derive(Component)]
pub struct WeaponPanel;
#[derive(Component)]
struct WeaponName;
#[derive(Component)]
struct AmmoNumber;
#[derive(Component)]
struct ReserveNumber;
#[derive(Component)]
struct MagPip(usize);
#[derive(Component)]
struct MagPipFill(usize);
#[derive(Component)]
struct ReloadRow;
#[derive(Component)]
struct ReloadFill;
#[derive(Component)]
struct GadgetSlot(usize);
#[derive(Component)]
struct GadgetLabel;
#[derive(Component)]
struct FuelBar;
#[derive(Component)]
struct FuelFill;
#[derive(Component)]
struct DetonateHint;
/// Under the crosshair.
#[derive(Component)]
struct ReticleHint;
/// `[1] CARBINE  [2] LAUNCHER`, for classes with a second weapon.
#[derive(Component)]
struct SlotsRow;
#[derive(Component)]
struct SlotLabel(u8);

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn((
            WeaponPanel,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(18),
                right: px(18),
                align_items: AlignItems::End,
                min_width: px(230),
                ..plate_node(UiRect::right(px(3)), UiRect::new(px(14), px(12), px(6), px(9)))
            },
            plate(),
        ))
        .with_children(|p| {
            p.spawn((SlotsRow, Node { column_gap: px(6), align_items: AlignItems::Center, display: Display::None, ..default() }))
                .with_children(|r| {
                    for slot in [1u8, 2] {
                        keycap(r, &slot.to_string());
                        r.spawn((SlotLabel(slot), Text::new(""), font(14.0), TextColor(MUTED), Node { margin: UiRect::right(px(6)), ..default() }));
                    }
                });
            p.spawn((WeaponName, Text::new(""), light(14.0), TextColor(MUTED)));
            p.spawn(Node { align_items: AlignItems::Baseline, column_gap: px(6), ..default() }).with_children(|r| {
                r.spawn((AmmoNumber, Text::new(""), bold(44.0), TextColor(TEXT), shadow()));
                r.spawn((ReserveNumber, Text::new(""), font(22.0), TextColor(MUTED)));
            });
            // One pip per spare magazine (the last one part-filled).
            p.spawn(Node { column_gap: px(4), ..default() }).with_children(|r| {
                for i in 0..MAX_PIPS {
                    r.spawn((
                        MagPip(i),
                        Node { width: px(22), height: px(5), overflow: Overflow::clip(), border_radius: BorderRadius::all(px(1)), ..default() },
                        BackgroundColor(TRACK),
                    ))
                    .with_child((MagPipFill(i), Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(TEXT)));
                }
            });
            p.spawn((ReloadRow, Node { width: percent(100), display: Display::None, ..default() }))
                .with_children(|r| bar(r, percent(100), 4.0, ACCENT, ReloadFill));
            // Gadget: [G] and icons / a fuel bar / a label; [F] detonate for engineers.
            p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, margin: UiRect::top(px(3)), ..default() })
                .with_children(|r| {
                    keycap(r, "G");
                    for i in 0..MAX_SLOTS {
                        r.spawn((
                            GadgetSlot(i),
                            Node { width: px(12), height: px(12), border: UiRect::all(px(1)), ..default() },
                            BackgroundColor(WARN),
                            BorderColor::all(Color::srgba(0.0, 0.0, 0.0, 0.5)),
                        ));
                    }
                    r.spawn((FuelBar, Node { display: Display::None, ..default() })).with_children(|f| bar(f, px(110), 6.0, ACCENT, FuelFill));
                    r.spawn((GadgetLabel, Text::new(""), light(14.0), TextColor(TEXT)));
                    r.spawn((DetonateHint, Node { column_gap: px(5), align_items: AlignItems::Center, margin: UiRect::left(px(8)), ..default() }))
                        .with_children(|d| {
                            keycap(d, "F");
                            d.spawn((Text::new("detonate"), light(14.0), TextColor(TEXT)));
                        });
                });
        });

    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: percent(50),
            width: percent(100),
            margin: UiRect::top(px(46)),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((ReticleHint, Text::new(""), bold(16.0), TextColor(TEXT), shadow()));
}

pub struct WeaponPlugin;

impl Plugin for WeaponPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (hide_in_vehicles, update_ammo, update_gadget, update_reticle_hint, update_slots).run_if(in_state(crate::GameState::Playing)),
        );
    }
}

/// Driving, the vehicle panel replaces this (a gunner still uses their own weapon).
fn hide_in_vehicles(local: Query<(Option<&Seated>, &Health), With<LocalPlayer>>, mut panel: Single<&mut Visibility, With<WeaponPanel>>) {
    let show = local.single().is_ok_and(|(seated, health)| seated.is_none_or(|s| s.seat.can_shoot()) && health.is_alive());
    panel.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
}

fn update_ammo(
    local: Query<&Weapon, With<LocalPlayer>>,
    mut name: Single<&mut Text, (With<WeaponName>, Without<AmmoNumber>, Without<ReserveNumber>)>,
    mut ammo: Single<(&mut Text, &mut TextColor), (With<AmmoNumber>, Without<WeaponName>, Without<ReserveNumber>)>,
    mut reserve: Single<(&mut Text, &mut TextColor), (With<ReserveNumber>, Without<WeaponName>, Without<AmmoNumber>)>,
    mut pips: Query<(&MagPip, &mut Node), Without<MagPipFill>>,
    mut pip_fills: Query<(&MagPipFill, &mut Node), Without<MagPip>>,
    mut reload_row: Single<&mut Node, (With<ReloadRow>, Without<MagPip>, Without<MagPipFill>, Without<ReloadFill>)>,
    mut reload_fill: Single<&mut Node, (With<ReloadFill>, Without<MagPip>, Without<MagPipFill>, Without<ReloadRow>)>,
) {
    let Ok(weapon) = local.single() else {
        return;
    };
    let spec = weapon.kind.spec();
    name.0 = spec.name.to_uppercase();
    ammo.0.0 = format!("{}", weapon.ammo);
    ammo.1.0 = if weapon.ammo == 0 {
        DANGER
    } else if weapon.ammo <= spec.magazine / 4 {
        WARN
    } else {
        TEXT
    };
    reserve.0.0 = format!("/ {}", weapon.reserve);
    reserve.1.0 = if weapon.reserve == 0 { DANGER } else { MUTED };
    let mags = weapon.reserve as f32 / spec.magazine as f32;
    for (pip, mut node) in &mut pips {
        node.display = if pip.0 < spec.spare as usize { Display::Flex } else { Display::None };
    }
    for (pip, mut node) in &mut pip_fills {
        node.width = percent(100.0 * (mags - pip.0 as f32).clamp(0.0, 1.0));
    }
    reload_row.display = if weapon.is_reloading() { Display::Flex } else { Display::None };
    reload_fill.width = percent(100.0 * (1.0 - weapon.reload as f32 / spec.reload_ticks as f32));
}

fn update_gadget(
    local: Query<(&Class, &Gadget), With<LocalPlayer>>,
    mut slots: Query<(&GadgetSlot, &mut Node, &mut BackgroundColor), (Without<FuelBar>, Without<FuelFill>, Without<DetonateHint>)>,
    mut fuel_bar: Single<&mut Node, (With<FuelBar>, Without<GadgetSlot>, Without<FuelFill>, Without<DetonateHint>)>,
    mut fuel_fill: Single<(&mut Node, &mut BackgroundColor), (With<FuelFill>, Without<GadgetSlot>, Without<FuelBar>, Without<DetonateHint>)>,
    mut detonate: Single<&mut Node, (With<DetonateHint>, Without<GadgetSlot>, Without<FuelBar>, Without<FuelFill>)>,
    mut label: Single<&mut Text, With<GadgetLabel>>,
) {
    let Ok((class, gadget)) = local.single() else {
        return;
    };
    let (slots_shown, round, color) = match class {
        Class::Assault => (GRENADES as usize, true, WARN),
        Class::Engineer => (CHARGES as usize, false, Color::srgb(1.0, 0.45, 0.3)),
        _ => (0, false, WARN),
    };
    // Dimmed while the throw / plant is cooling down.
    let ready = 1.0 - 0.5 * (gadget.cooldown as f32 / GADGET_COOLDOWN as f32);
    for (slot, mut node, mut bg) in &mut slots {
        node.display = if slot.0 < slots_shown { Display::Flex } else { Display::None };
        node.border_radius = if round { BorderRadius::MAX } else { BorderRadius::all(px(2)) };
        bg.0 = if (slot.0 as u8) < gadget.charges { color.with_alpha(ready) } else { TRACK };
    }
    fuel_bar.display = if *class == Class::Recon { Display::Flex } else { Display::None };
    let fuel = gadget.fuel as f32 / JET_FUEL as f32;
    fuel_fill.0.width = percent(100.0 * fuel);
    fuel_fill.1.0 = if fuel < 0.25 { WARN } else { ACCENT };
    detonate.display = if *class == Class::Engineer { Display::Flex } else { Display::None };
    label.0 = match class {
        Class::Assault => "grenade".into(),
        Class::Engineer => "charge / repair".into(),
        Class::Medic => "heal + hand out ammo".into(),
        Class::Recon => "jetpack".into(),
    };
}

fn update_slots(
    local: Query<(&Weapon, &Loadout), With<LocalPlayer>>,
    mut row: Single<&mut Node, With<SlotsRow>>,
    mut labels: Query<(&SlotLabel, &mut Text, &mut TextColor)>,
) {
    let Ok((weapon, loadout)) = local.single() else {
        return;
    };
    let Some(other) = loadout.holstered else {
        row.display = Display::None;
        return;
    };
    row.display = Display::Flex;
    let (primary, secondary) = if loadout.secondary_active { (other, *weapon) } else { (*weapon, other) };
    for (label, mut text, mut color) in &mut labels {
        let (w, active) = if label.0 == 1 { (primary, !loadout.secondary_active) } else { (secondary, loadout.secondary_active) };
        // The launcher shows how many rockets it has in all.
        text.0 = if label.0 == 2 {
            format!("{} x{}", short_name(w.kind), w.ammo + w.reserve)
        } else {
            short_name(w.kind).into()
        };
        color.0 = if active { ACCENT } else if label.0 == 2 && w.is_dry() { DANGER } else { MUTED };
    }
}

fn short_name(kind: shared::weapon::WeaponKind) -> &'static str {
    use shared::weapon::WeaponKind;
    match kind {
        WeaponKind::Rifle => "RIFLE",
        WeaponKind::Carbine => "CARBINE",
        WeaponKind::Marksman => "MARKSMAN",
        WeaponKind::Launcher => "LAUNCHER",
        WeaponKind::Smg => "SMG",
        WeaponKind::GrenadeLauncher => "GRENADES",
    }
}

fn update_reticle_hint(
    local: Query<(&Weapon, &Health, Option<&Seated>, &PlayerId, Option<&shared::lockon::LockOn>), With<LocalPlayer>>,
    rockets: Query<&RocketMarker>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut hint: Single<(&mut Text, &mut TextColor), With<ReticleHint>>,
) {
    let (text, color) = &mut *hint;
    let Ok((weapon, health, seated, me, lock)) = local.single() else {
        text.0.clear();
        return;
    };
    let lock = lock.copied().unwrap_or_default();
    let spec = weapon.kind.spec();
    let launcher = weapon.kind == shared::weapon::WeaponKind::Launcher;
    let steering = launcher && mouse.pressed(MouseButton::Left) && rockets.iter().any(|r| r.0 == me.0);
    let (msg, c) = if !health.is_alive() || seated.is_some_and(|s| !s.seat.can_shoot()) {
        ("", TEXT)
    } else if steering {
        ("STEERING ROCKET", ACCENT)
    } else if weapon.is_reloading() {
        ("RELOADING", ACCENT)
    } else if weapon.is_dry() {
        ("NO AMMO", DANGER)
    } else if weapon.ammo == 0 {
        ("[R] RELOAD", WARN)
    } else if launcher && weapon.ammo > 0 && lock.locked() {
        ("LOCKED: FIRE", DANGER)
    } else if launcher && weapon.ammo > 0 && lock.target.is_some() {
        ("LOCKING...", WARN)
    } else if launcher && weapon.ammo > 0 {
        ("HOLD FIRE TO STEER   AIM AT AIRCRAFT TO LOCK", MUTED)
    } else if weapon.reserve == 0 && weapon.ammo <= spec.magazine / 3 {
        ("LOW AMMO", WARN)
    } else {
        ("", TEXT)
    };
    if text.0 != msg {
        text.0 = msg.into();
    }
    color.0 = c;
}

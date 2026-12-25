//! Bottom centre. In a vehicle: its name and your seat, who's aboard, a segmented hull bar, the
//! gun (the tank's shells as pips with the reload; the gunship's heat bar), speed and altitude, and
//! the controls (which fade out after a few seconds). On foot by a vehicle: a key-cap prompt,
//! `[E] drive tank`. By an ammo crate or on a pad: a chip saying what it's doing for you
//! (resupplying, rearming) or why it won't (the other team holds it).

use super::style::*;
use crate::player::LocalPlayer;
use avian3d::prelude as av;
use bevy::prelude::*;
use shared::conquest::Team;
use shared::protocol::*;
use shared::conquest::{ControlPoint, POINT_COUNT, PointState};
use shared::map::SupplyKind;
use shared::supply::{CRATE_RANGE, in_reach, on_pad, supplies};
use shared::vehicle::{ENTER_RANGE, HEAT_MAX, MISSILE_RACK, MissileRack, MountedGun, Seat, Seated, Vehicle, VehicleHealth, VehicleWeapon};

const HULL_SEGMENTS: usize = 20;
/// The most rounds any vehicle gun shows as pips (the tank's 12 shells).
const MAX_SHELLS: usize = 12;
/// The controls show for this long after getting in, then fade.
const HINT_SECS: f32 = 6.0;

#[derive(Component)]
struct VehiclePanel;
#[derive(Component)]
struct VehicleName;
#[derive(Component)]
struct SeatName;
#[derive(Component)]
struct SeatDot(usize);
#[derive(Component)]
struct HullSeg(usize);
#[derive(Component)]
struct HullPercent;
#[derive(Component)]
struct ShellsRow;
#[derive(Component)]
struct ShellsLabel;
#[derive(Component)]
struct ShellPip(usize);
#[derive(Component)]
struct GunStatus;
#[derive(Component)]
struct HeatRow;
#[derive(Component)]
struct HeatFill;
#[derive(Component)]
struct HeatStatus;
#[derive(Component)]
struct BoostRow;
#[derive(Component)]
struct BoostFill;
#[derive(Component)]
struct Stats;
#[derive(Component)]
struct ControlsHint;
/// On foot next to a vehicle: `[E] drive tank`.
#[derive(Component)]
struct EnterPrompt;
#[derive(Component)]
struct EnterPromptText;
/// By a crate or on a pad.
#[derive(Component)]
struct SupplyChip;
#[derive(Component)]
struct SupplyText;
#[derive(Component)]
struct SupplyBar;
#[derive(Component)]
struct SupplyFill;

fn label(text: &str) -> impl Bundle {
    (Text::new(text), bold(12.0), TextColor(MUTED), Node { width: px(48), ..default() })
}

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: px(18),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(8),
            ..default()
        })
        .with_children(|col| {
            col.spawn((
                SupplyChip,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(4),
                    padding: UiRect::axes(px(12), px(5)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(PLATE),
                Visibility::Hidden,
            ))
            .with_children(|c| {
                c.spawn((SupplyText, Text::new(""), bold(15.0), TextColor(ACCENT)));
                c.spawn((SupplyBar, Node::default())).with_children(|b| bar(b, px(160), 4.0, ACCENT, SupplyFill));
            });
            // The enter prompt sits above where the panel goes.
            col.spawn((
                EnterPrompt,
                Node {
                    column_gap: px(8),
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(px(10), px(5)),
                    border_radius: BorderRadius::all(px(4)),
                    margin: UiRect::bottom(px(90)),
                    ..default()
                },
                BackgroundColor(PLATE),
                Visibility::Hidden,
            ))
            .with_children(|p| {
                keycap(p, "E");
                p.spawn((EnterPromptText, Text::new(""), font(17.0), TextColor(TEXT)));
            });

            col.spawn((
                VehiclePanel,
                Node { min_width: px(380), ..plate_node(UiRect::top(px(2)), UiRect::new(px(14), px(14), px(7), px(9))) },
                plate(),
                Visibility::Hidden,
            ))
            .with_children(|p| {
                // Name, seat, and who's aboard.
                p.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                    r.spawn((VehicleName, Text::new(""), bold(19.0), TextColor(TEXT)));
                    r.spawn((SeatName, Text::new(""), light(14.0), TextColor(MUTED), Node { flex_grow: 1.0, ..default() }));
                    for i in 0..Seat::ALL.len() {
                        r.spawn((
                            SeatDot(i),
                            Node { width: px(9), height: px(9), border: UiRect::all(px(1)), border_radius: BorderRadius::MAX, ..default() },
                            BorderColor::all(MUTED),
                            BackgroundColor(Color::NONE),
                        ));
                    }
                });
                // Hull.
                p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                    r.spawn(label("HULL"));
                    r.spawn(Node { column_gap: px(2), ..default() }).with_children(|segs| {
                        for i in 0..HULL_SEGMENTS {
                            segs.spawn((
                                Node { width: px(12), height: px(11), overflow: Overflow::clip(), border_radius: BorderRadius::all(px(1)), ..default() },
                                BackgroundColor(TRACK),
                            ))
                            .with_child((HullSeg(i), Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(ACCENT)));
                        }
                    });
                    r.spawn((HullPercent, Text::new(""), bold(15.0), TextColor(TEXT), Node { margin: UiRect::left(px(4)), ..default() }));
                });
                // The tank's shells.
                p.spawn((ShellsRow, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() })).with_children(|r| {
                    r.spawn((ShellsLabel, label("SHELLS")));
                    r.spawn(Node { column_gap: px(3), ..default() }).with_children(|pips| {
                        for i in 0..MAX_SHELLS {
                            pips.spawn((
                                ShellPip(i),
                                Node { width: px(8), height: px(15), border_radius: BorderRadius::all(px(2)), ..default() },
                                BackgroundColor(WARN),
                            ));
                        }
                    });
                    r.spawn((GunStatus, Text::new(""), bold(14.0), TextColor(ACCENT), Node { margin: UiRect::left(px(6)), ..default() }));
                });
                // The autocannon's heat.
                p.spawn((HeatRow, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() })).with_children(|r| {
                    r.spawn(label("HEAT"));
                    bar(r, px(258), 8.0, ACCENT, HeatFill);
                    r.spawn((HeatStatus, Text::new(""), bold(14.0), TextColor(DANGER), Node { margin: UiRect::left(px(4)), ..default() }));
                });
                // The Wasp's boost.
                p.spawn((BoostRow, Node { column_gap: px(6), align_items: AlignItems::Center, display: Display::None, ..default() })).with_children(|r| {
                    r.spawn(label("BOOST"));
                    bar(r, px(258), 6.0, ACCENT, BoostFill);
                });
                p.spawn((Stats, Text::new(""), font(15.0), TextColor(TEXT)));
                p.spawn((ControlsHint, Text::new(""), light(13.0), TextColor(MUTED)));
            });
        });
}

pub struct VehicleHudPlugin;

impl Plugin for VehicleHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_panel, update_prompt, update_supply_chip).run_if(in_state(crate::GameState::Playing)));
    }
}

type Info<'a> = (
    Entity,
    &'a Vehicle,
    &'a av::Position,
    &'a av::LinearVelocity,
    &'a VehicleHealth,
    &'a VehicleWeapon,
    Option<&'a shared::vehicle::BikeState>,
    Option<&'a MissileRack>,
    Option<&'a MountedGun>,
);

fn controls(kind: Vehicle, seat: Seat) -> &'static str {
    match (kind, seat) {
        (Vehicle::Buggy, Seat::Driver) => "W/S throttle   A/D steer   Shift boost   Space hop   C to the gun   E get out",
        (Vehicle::Buggy, Seat::Weapons) => "mouse aims the gun   LMB fire in bursts   C to the wheel   E get out",
        (Vehicle::Tank, Seat::Driver) => "W/S throttle   A/D steer   mouse aims the turret (it takes a moment to come round)   LMB fire   1 cannon / 2 machine gun   RMB sight (3x)   C change seat   E get out",
        (Vehicle::Gunship, Seat::Driver) => "W/S/A/D thrust   Space up   Shift down   mouse steers   LMB fire in bursts   RMB sight   X flares   C change seat   E get out",
        (Vehicle::Bike, Seat::Gunner) => "fire at will (you're the passenger)   C change seat   E get out",
        (Vehicle::Bike, Seat::Driver) => "W throttle   S brake   mouse steers (pull up at speed to climb)   Space boost   A/D dodge   LMB fire   X flares   E get out",
        (_, Seat::Gunner) => "fire at will   C change seat   E get out",
        (_, Seat::Weapons) => "mouse aims   LMB fire a missile, keep it held to steer it   RMB zoom   C change seat   E get out",
    }
}

fn update_panel(
    local: Query<(&Health, &Team, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<Info>,
    seats: Query<(&Seated, &Team)>,
    time: Res<Time>,
    mut boarded: Local<(Option<Entity>, f32)>,
    mut panel: Single<&mut Visibility, With<VehiclePanel>>,
    mut texts: ParamSet<(
        Single<&mut Text, With<VehicleName>>,
        Single<&mut Text, With<SeatName>>,
        Single<(&mut Text, &mut TextColor), With<HullPercent>>,
        Single<(&mut Text, &mut TextColor), With<GunStatus>>,
        Single<&mut Text, With<HeatStatus>>,
        Single<&mut Text, With<Stats>>,
        Single<(&mut Text, &mut TextColor), With<ControlsHint>>,
        Single<&mut Text, With<ShellsLabel>>,
    )>,
    mut dots: Query<(&SeatDot, &mut BackgroundColor, &mut Visibility), (Without<HullSeg>, Without<ShellPip>, Without<HeatFill>, Without<VehiclePanel>, Without<BoostFill>)>,
    // Everything whose size or colour changes (they all touch `Node`, so they share a set).
    mut nodes: ParamSet<(
        Query<(&HullSeg, &mut Node, &mut BackgroundColor)>,
        Single<&mut Node, With<ShellsRow>>,
        Single<&mut Node, With<HeatRow>>,
        Query<(&ShellPip, &mut Node, &mut BackgroundColor)>,
        Single<(&mut Node, &mut BackgroundColor), With<HeatFill>>,
        Single<&mut Node, With<BoostRow>>,
        Single<(&mut Node, &mut BackgroundColor), With<BoostFill>>,
    )>,
) {
    let seated = local.single().ok().filter(|(h, ..)| h.is_alive()).and_then(|(_, team, s)| s.map(|s| (*s, *team)));
    let Some((seated, team, (e, kind, pos, vel, hp, gun, bike, rack, mounted))) =
        seated.and_then(|(s, team)| vehicles.get(s.vehicle).ok().map(|v| (s, team, v)))
    else {
        panel.set_if_neq(Visibility::Hidden);
        *boarded = (None, 0.0);
        return;
    };
    panel.set_if_neq(Visibility::Inherited);
    if boarded.0 != Some(e) {
        *boarded = (Some(e), 0.0);
    }
    boarded.1 += time.delta_secs();
    let spec = kind.spec();
    let driver = seated.seat == Seat::Driver;

    texts.p0().0 = spec.name.to_uppercase();
    texts.p1().0 = if driver { if kind.is_aircraft() { "PILOT" } else { "DRIVER" } } else { "GUNNER" }.into();
    for (dot, mut bg, mut vis) in &mut dots {
        let seat = Seat::ALL[dot.0];
        vis.set_if_neq(if kind.has_seat(seat) { Visibility::Inherited } else { Visibility::Hidden });
        bg.0 = seats.iter().find(|(s, _)| s.vehicle == e && s.seat == seat).map_or(Color::NONE, |(_, t)| t.color());
    }

    let f = hp.0 as f32 / kind.max_health() as f32;
    let hull_color = if f < 0.3 { DANGER } else if f < 0.6 { WARN } else { team.color() };
    for (seg, mut node, mut bg) in &mut nodes.p0() {
        node.width = percent(100.0 * (f * HULL_SEGMENTS as f32 - seg.0 as f32).clamp(0.0, 1.0));
        bg.0 = hull_color;
    }
    {
        let mut p = texts.p2();
        p.0.0 = format!("{:.0}%", f * 100.0);
        p.1.0 = if f < 0.3 { DANGER } else { TEXT };
    }

    // The gun (for its driver).
    let gun_spec = spec.gun.filter(|_| driver);
    let shells = gun_spec.filter(|g| g.magazine > 0);
    // Heat: the gunship's autocannon, or the tank's machine gun.
    // (And a mounted gun's, for whoever's at it.)
    let mounted = mounted.filter(|_| seated.seat == Seat::Weapons);
    let heats = gun_spec
        .filter(|g| g.heat_per_shot > 0)
        .or(spec.coax.filter(|g| driver && g.heat_per_shot > 0))
        .or(spec.mount.filter(|_| mounted.is_some()));
    // The missiles (for the gunship's gunner), in the same row.
    let rack = rack.filter(|_| seated.seat == Seat::Weapons);
    nodes.p1().display = if shells.is_some() || rack.is_some() { Display::Flex } else { Display::None };
    nodes.p2().display = if heats.is_some() { Display::Flex } else { Display::None };
    let row_label = if rack.is_some() { "MISSILES" } else { "SHELLS" };
    if texts.p7().0 != row_label {
        texts.p7().0 = row_label.into();
    }
    if let Some(r) = rack {
        for (pip, mut node, mut bg) in &mut nodes.p3() {
            node.display = if pip.0 < MISSILE_RACK as usize { Display::Flex } else { Display::None };
            bg.0 = if (pip.0 as u16) < r.ammo { WARN } else { TRACK };
        }
        let mut status = texts.p3();
        (status.0.0, status.1.0) = if r.ammo == 0 {
            ("EMPTY: rearm on a pad".into(), DANGER)
        } else if r.cooldown == 0 {
            ("READY".into(), ACCENT)
        } else {
            (format!("{:.1}s", r.cooldown as f32 / shared::FIXED_TIMESTEP_HZ as f32), WARN)
        };
    } else if let Some(g) = shells {
        for (pip, mut node, mut bg) in &mut nodes.p3() {
            node.display = if pip.0 < g.magazine as usize { Display::Flex } else { Display::None };
            bg.0 = if (pip.0 as u16) < gun.ammo { WARN } else { TRACK };
        }
        let mut status = texts.p3();
        (status.0.0, status.1.0) = if gun.coax_active {
            ("MACHINE GUN  [1] cannon".into(), ACCENT)
        } else if gun.ammo == 0 {
            ("EMPTY: rearm on a pad".into(), DANGER)
        } else if gun.cooldown == 0 {
            ("READY".into(), ACCENT)
        } else {
            (format!("{:.1}s", gun.cooldown as f32 / shared::FIXED_TIMESTEP_HZ as f32), WARN)
        };
    }
    if heats.is_some() {
        let (heat, overheated) = mounted.map_or((gun.heat, gun.overheated), |m| (m.heat, m.overheated));
        let h = heat as f32 / HEAT_MAX as f32;
        let mut heat = nodes.p4();
        heat.0.width = percent(100.0 * h);
        heat.1.0 = if overheated {
            DANGER
        } else if h > 0.7 {
            mix(WARN, DANGER, (h - 0.7) / 0.3)
        } else {
            mix(ACCENT, WARN, h / 0.7)
        };
        texts.p4().0 = if overheated { "OVERHEATED".into() } else { String::new() };
    }

    nodes.p5().display = if bike.is_some() { Display::Flex } else { Display::None };
    if let Some(bike) = bike {
        let f = bike.boost as f32 / shared::vehicle::BIKE_BOOST_MAX as f32;
        let mut fill = nodes.p6();
        fill.0.width = percent(100.0 * f);
        fill.1.0 = if f < 0.25 { WARN } else { ACCENT };
    }

    let speed = vel.0.length() * 3.6;
    texts.p5().0 = if kind.is_aircraft() {
        format!("{speed:.0} km/h     ALT {:.0} m", pos.0.y - shared::terrain::height_at(pos.0))
    } else {
        format!("{speed:.0} km/h")
    };

    let mut hint = texts.p6();
    hint.0.0 = controls(*kind, seated.seat).into();
    hint.1.0 = MUTED.with_alpha(0.9 * (1.0 - (boarded.1 - HINT_SECS).clamp(0.0, 1.0)));
}

fn update_prompt(
    local: Query<(&Position, &Health, Has<Seated>), With<LocalPlayer>>,
    vehicles: Query<(Entity, &Vehicle, &av::Position)>,
    seats: Query<&Seated>,
    mut prompt: Single<&mut Visibility, With<EnterPrompt>>,
    mut text: Single<&mut Text, With<EnterPromptText>>,
) {
    let Ok((pos, health, seated)) = local.single() else {
        return;
    };
    let near = (!seated && health.is_alive())
        .then(|| {
            vehicles.iter().find(|(_, kind, vpos)| {
                let h = kind.half();
                (vpos.0 - pos.0).with_y(0.0).length() < ENTER_RANGE + h.x.max(h.z) * 0.6
            })
        })
        .flatten();
    let Some((e, kind, _)) = near else {
        prompt.set_if_neq(Visibility::Hidden);
        return;
    };
    let taken = |seat| seats.iter().any(|s| s.vehicle == e && s.seat == seat);
    let name = kind.spec().name.to_lowercase();
    text.0 = if !taken(Seat::Driver) {
        format!("{} {name}", if kind.is_aircraft() { "fly" } else { "drive" })
    } else if kind.has_seat(Seat::Weapons) && !taken(Seat::Weapons) {
        format!("{} ({name})", if *kind == Vehicle::Gunship { "take the gunner's seat" } else { "man the gun" })
    } else if kind.has_seat(Seat::Gunner) && !taken(Seat::Gunner) {
        format!("ride as gunner ({name})")
    } else {
        format!("the {name} is full")
    };
    prompt.set_if_neq(Visibility::Inherited);
}

fn update_supply_chip(
    local: Query<(&Position, &Health, &Team, &Weapon, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<(&Vehicle, &av::Position, &VehicleHealth, &VehicleWeapon)>,
    cps: Query<(&ControlPoint, &PointState)>,
    mut chip: Single<&mut Visibility, With<SupplyChip>>,
    mut text: Single<(&mut Text, &mut TextColor), With<SupplyText>>,
    mut bar_node: Single<&mut Node, (With<SupplyBar>, Without<SupplyFill>)>,
    mut fill: Single<&mut Node, (With<SupplyFill>, Without<SupplyBar>)>,
) {
    let mut owners = [None; POINT_COUNT];
    for (cp, st) in &cps {
        owners[cp.0 as usize] = st.owner;
    }
    let Ok((pos, health, team, weapon, seated)) = local.single() else {
        return;
    };
    let point = |i: usize| shared::conquest::points()[i].name;
    // (message, colour, progress if any)
    let shown: Option<(String, Color, Option<f32>)> = if !health.is_alive() {
        None
    } else if let Some(s) = seated {
        vehicles.get(s.vehicle).ok().filter(|_| s.seat == Seat::Driver).and_then(|(kind, vpos, hull, gun)| {
            let pad = supplies().iter().find(|p| p.kind == SupplyKind::Pad && on_pad(p.pos, *kind, vpos.0))?;
            Some(match owners[pad.point] {
                Some(t) if t == *team => {
                    let full = !gun.needs_ammo(*kind) && hull.0 >= kind.max_health();
                    let progress = match kind.spec().gun.filter(|g| g.magazine > 0) {
                        Some(g) if gun.ammo < g.magazine => gun.ammo as f32 / g.magazine as f32,
                        _ => hull.0 as f32 / kind.max_health() as f32,
                    };
                    if full { ("PAD: ALL SET".into(), ACCENT, None) } else { ("REARMING + REPAIRING".into(), ACCENT, Some(progress)) }
                }
                Some(t) => (format!("{} PAD: NOT FOR YOU", t.name().to_uppercase()), DANGER, None),
                None => (format!("PAD OFFLINE: CAPTURE {}", point(pad.point)), WARN, None),
            })
        })
    } else {
        supplies().iter().find(|c| c.kind == SupplyKind::Ammo && in_reach(c.pos, pos.0, CRATE_RANGE)).map(|c| match owners[c.point] {
            Some(t) if t == *team => {
                let max = weapon.kind.spec().max_reserve();
                if weapon.is_full() {
                    ("AMMO FULL".into(), ACCENT, None)
                } else {
                    ("RESUPPLYING".into(), ACCENT, Some(weapon.reserve as f32 / max as f32))
                }
            }
            Some(t) => (format!("{} CRATE: NOT FOR YOU", t.name().to_uppercase()), DANGER, None),
            None => (format!("CRATE OFFLINE: CAPTURE {}", point(c.point)), WARN, None),
        })
    };
    let Some((msg, color, progress)) = shown else {
        chip.set_if_neq(Visibility::Hidden);
        return;
    };
    chip.set_if_neq(Visibility::Inherited);
    text.0.0 = msg;
    text.1.0 = color;
    bar_node.display = if progress.is_some() { Display::Flex } else { Display::None };
    fill.width = percent(100.0 * progress.unwrap_or(0.0));
}

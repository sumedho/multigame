//! The start menu: your name, the server, team and class, sound and mouse settings, and Deploy.
//! Shown over a slow fly-around of the map until you deploy; then the client connects.

use crate::conquest::{ClassChoice, parse_team};
use crate::player::FpsCamera;
use crate::settings::{MAX_SENSITIVITY, MIN_SENSITIVITY, Settings};
use crate::sound::{PlaySfx, Sfx};
use crate::{Args, GameState};
use bevy::audio::{GlobalVolume, Volume};
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex, TabNavigationPlugin};
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::Pressed;
use bevy::ui_widgets::{Activate, Button, TextInput};
use shared::classes::Class;
use shared::conquest::Team;
use shared::protocol::{MAX_NAME_LEN, sanitize_name};

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TabNavigationPlugin>() {
            app.add_plugins(TabNavigationPlugin);
        }
        app.add_message::<DeployRequest>()
            .add_systems(OnEnter(GameState::Menu), spawn_menu)
            .add_systems(OnExit(GameState::Menu), despawn_menu)
            .add_systems(
                Update,
                (style_buttons, refresh_labels, deploy_on_enter, orbit_camera).run_if(in_state(GameState::Menu)),
            )
            .add_observer(on_activate);
    }
}

#[derive(Component)]
struct MenuRoot;

#[derive(Component, Clone, Copy, PartialEq, Debug)]
enum Action {
    Team,
    Class,
    VolumeDown,
    VolumeUp,
    MusicDown,
    MusicUp,
    MouseDown,
    MouseUp,
    Graphics,
    Shake,
    Deploy,
}

#[derive(Component)]
pub struct NameField;
#[derive(Component)]
struct ServerField;
#[derive(Component)]
struct ErrorText;

/// A text whose content is derived from the settings.
#[derive(Component, Clone, Copy)]
enum Label {
    Team,
    Class,
    ClassBlurb,
    Volume,
    Music,
    Mouse,
    Graphics,
    Shake,
}

const PANEL: Color = Color::srgba(0.04, 0.06, 0.09, 0.93);
const FIELD: Color = Color::srgb(0.10, 0.13, 0.18);
const BUTTON: Color = Color::srgb(0.13, 0.17, 0.23);
const BUTTON_HOVER: Color = Color::srgb(0.19, 0.25, 0.33);
const BUTTON_PRESSED: Color = Color::srgb(0.10, 0.45, 0.55);
const ACCENT: Color = Color::srgb(0.30, 0.90, 1.0);
const DIM: Color = Color::srgb(0.62, 0.68, 0.75);

fn font(size: f32) -> TextFont {
    crate::hud::hud_font(size)
}

fn spawn_menu(mut commands: Commands, settings: Res<Settings>, args: Res<Args>) {
    // The server field shows (in order) an address given on the command line or in the page URL,
    // the last one you used, or the default.
    // First time: suggest a name, so Deploy works straight away.
    let name = if settings.name.is_empty() {
        format!("Recruit-{:04}", getrandom::u32().unwrap_or(0) % 10_000)
    } else {
        settings.name.clone()
    };
    // (A page served by the game server is for that server: it beats the last one used.)
    let server = crate::net::explicit_server(&args)
        .or_else(|| crate::net::page_from_server().then(crate::net::fallback_server))
        .map(|a| a.to_string())
        .or_else(|| (!settings.server.is_empty()).then(|| settings.server.clone()))
        .unwrap_or_else(|| crate::net::fallback_server().to_string());

    commands
        .spawn((
            MenuRoot,
            Node {
                width: percent(100),
                height: percent(100),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            GlobalZIndex(100),
            TabGroup::default(),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(10),
                    padding: UiRect::all(px(28)),
                    width: px(520),
                    border_radius: BorderRadius::all(px(10)),
                    ..default()
                },
                BackgroundColor(PANEL),
            ))
            .with_children(|panel| {
                panel.spawn((Text::new("MULTIGAME"), font(44.0), TextColor(ACCENT), TextShadow::default()));
                panel.spawn((
                    Text::new("Combined-arms conquest. Two teams, five points, hover tanks."),
                    font(14.0),
                    TextColor(DIM),
                    Node { margin: UiRect::bottom(px(12)), ..default() },
                ));

                row(panel, "Callsign", |r| {
                    r.spawn(text_field(NameField, &name, 0, Some(MAX_NAME_LEN)))
                        .insert(AutoFocus);
                });
                row(panel, "Server", |r| {
                    r.spawn(text_field(ServerField, &server, 1, Some(40)));
                });
                row(panel, "Team", |r| {
                    r.spawn(button(Action::Team, 2, 240.0)).with_child((Label::Team, Text::new(""), font(18.0)));
                });
                row(panel, "Class", |r| {
                    r.spawn(button(Action::Class, 3, 240.0)).with_child((Label::Class, Text::new(""), font(18.0)));
                });
                // In a column of its own exact width: with a margin instead, its height is measured
                // as if it had the whole panel's width, and it ran into the row below. Room for the
                // longest, so the rows don't move as you click through the classes.
                panel
                    .spawn(Node { margin: UiRect::left(px(150)), width: px(314), min_height: px(50), flex_shrink: 0.0, ..default() })
                    .with_child((Label::ClassBlurb, Text::new(""), font(13.0), TextColor(DIM)));
                row(panel, "Volume", |r| {
                    r.spawn(button(Action::VolumeDown, 4, 44.0)).with_child((Text::new("-"), font(20.0)));
                    r.spawn((Label::Volume, Text::new(""), font(18.0), Node { width: px(80), ..default() }))
                        .insert(TextLayout::justify(Justify::Center));
                    r.spawn(button(Action::VolumeUp, 5, 44.0)).with_child((Text::new("+"), font(20.0)));
                });
                row(panel, "Music", |r| {
                    r.spawn(button(Action::MusicDown, 6, 44.0)).with_child((Text::new("-"), font(20.0)));
                    r.spawn((Label::Music, Text::new(""), font(18.0), Node { width: px(80), ..default() }))
                        .insert(TextLayout::justify(Justify::Center));
                    r.spawn(button(Action::MusicUp, 7, 44.0)).with_child((Text::new("+"), font(20.0)));
                });
                row(panel, "Mouse", |r| {
                    r.spawn(button(Action::MouseDown, 8, 44.0)).with_child((Text::new("-"), font(20.0)));
                    r.spawn((Label::Mouse, Text::new(""), font(18.0), Node { width: px(80), ..default() }))
                        .insert(TextLayout::justify(Justify::Center));
                    r.spawn(button(Action::MouseUp, 9, 44.0)).with_child((Text::new("+"), font(20.0)));
                });

                row(panel, "Graphics", |r| {
                    r.spawn(button(Action::Graphics, 10, 240.0)).with_child((Label::Graphics, Text::new(""), font(18.0)));
                });

                row(panel, "Camera shake", |r| {
                    r.spawn(button(Action::Shake, 11, 240.0)).with_child((Label::Shake, Text::new(""), font(18.0)));
                });

                panel
                    .spawn(button(Action::Deploy, 12, 464.0))
                    .insert(Node {
                        height: px(54),
                        margin: UiRect::top(px(14)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    })
                    .with_child((Text::new("DEPLOY"), font(26.0), TextColor(ACCENT)));
                panel.spawn((ErrorText, Text::new(""), font(14.0), TextColor(Color::srgb(1.0, 0.45, 0.4))));
                panel.spawn((
                    Text::new("Tab: next field   Enter: deploy\nIn game: WASD, mouse (right: aim), E vehicles, G gadget, Tab scores"),
                    font(12.0),
                    TextColor(DIM),
                ));
            });
        });
}

fn row(panel: &mut ChildSpawnerCommands, label: &str, contents: impl FnOnce(&mut ChildSpawnerCommands)) {
    panel
        .spawn(Node { align_items: AlignItems::Center, column_gap: px(8), ..default() })
        .with_children(|r| {
            r.spawn((Text::new(label), font(16.0), TextColor(DIM), Node { width: px(142), ..default() }));
            contents(r);
        });
}

fn text_field(marker: impl Component, value: &str, tab: i32, max: Option<usize>) -> impl Bundle {
    let mut editable = EditableText::new(value);
    editable.max_characters = max;
    (
        marker,
        TextInput,
        editable,
        TextCursorStyle::default(),
        font(18.0),
        TextLayout::no_wrap(),
        TabIndex(tab),
        Node {
            width: px(310),
            padding: UiRect::axes(px(10), px(7)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(4)),
            overflow: Overflow::clip_x(),
            ..default()
        },
        BackgroundColor(FIELD),
        BorderColor::all(Color::srgb(0.25, 0.32, 0.4)),
    )
}

fn button(action: Action, tab: i32, width: f32) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        TabIndex(tab),
        Node {
            width: px(width),
            height: px(38),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(BUTTON),
    )
}

fn despawn_menu(roots: Query<Entity, With<MenuRoot>>, mut focus: ResMut<InputFocus>, mut commands: Commands) {
    for root in &roots {
        commands.entity(root).despawn();
    }
    focus.clear();
}

fn style_buttons(
    mut buttons: Query<(&Hovered, Has<Pressed>, &mut BackgroundColor), With<Action>>,
    focus: Res<InputFocus>,
    mut fields: Query<(Entity, &mut BorderColor), With<TextInput>>,
) {
    for (hovered, pressed, mut bg) in &mut buttons {
        bg.set_if_neq(BackgroundColor(if pressed {
            BUTTON_PRESSED
        } else if hovered.0 {
            BUTTON_HOVER
        } else {
            BUTTON
        }));
    }
    // Highlight the text field being typed in.
    for (entity, mut border) in &mut fields {
        let color = if focus.get() == Some(entity) { ACCENT } else { Color::srgb(0.25, 0.32, 0.4) };
        border.set_if_neq(BorderColor::all(color));
    }
}

fn class_of(settings: &Settings) -> Class {
    Class::ALL.into_iter().find(|c| c.name().eq_ignore_ascii_case(&settings.class)).unwrap_or_default()
}

fn blurb(class: Class) -> &'static str {
    match class {
        Class::Assault => "Plasma rifle, and a grenade launcher (2): aim with the range marks on its sight; grenades arm after 12 m. G throws a hand grenade.",
        Class::Engineer => "Carbine, and a rocket launcher (2): hold fire to steer, or to lock onto aircraft. G repairs a vehicle or sticks a charge on a wall; F sets charges off.",
        Class::Medic => "Carbine. Hold G to heal and hand ammo to the nearest teammate who needs it, or heal yourself.",
        Class::Recon => "Marksman rifle, and an SMG (2): deadly up close, weak past 15 m. Hold G for the jetpack.",
    }
}

fn refresh_labels(settings: Res<Settings>, mut labels: Query<(&Label, &mut Text, Option<&mut TextColor>)>) {
    if !settings.is_changed() {
        return;
    }
    for (label, mut text, color) in &mut labels {
        let (value, tint) = match label {
            Label::Team => match parse_team(&settings.team) {
                Some(team) => (team.name().to_uppercase(), team.color()),
                None => ("AUTO (balance)".into(), Color::WHITE),
            },
            Label::Class => (class_of(&settings).name().to_uppercase(), Color::WHITE),
            Label::ClassBlurb => (blurb(class_of(&settings)).into(), DIM),
            Label::Volume => (format!("{:.0}%", settings.volume * 100.0), Color::WHITE),
            Label::Music => (if settings.music > 0.0 { format!("{:.0}%", settings.music * 100.0) } else { "OFF".into() }, Color::WHITE),
            Label::Mouse => (format!("{:.1}x", settings.sensitivity), Color::WHITE),
            Label::Shake => (if settings.shake { "ON" } else { "OFF" }.into(), Color::WHITE),
            Label::Graphics => (
                match settings.graphics() {
                    crate::settings::Graphics::High => "HIGH",
                    crate::settings::Graphics::Medium => "MEDIUM (fewer shadows)",
                    crate::settings::Graphics::Low => "LOW (no shadows or glow)",
                }
                .into(),
                Color::WHITE,
            ),
        };
        text.0 = value;
        if let Some(mut c) = color {
            c.0 = tint;
        }
    }
}

fn on_activate(
    activate: On<Activate>,
    actions: Query<&Action>,
    mut settings: ResMut<Settings>,
    mut volume: ResMut<GlobalVolume>,
    mut sfx: MessageWriter<PlaySfx>,
    mut deploy: MessageWriter<DeployRequest>,
) {
    let Ok(action) = actions.get(activate.entity) else {
        return;
    };
    sfx.write(PlaySfx::local(Sfx::Click));
    match action {
        Action::Team => {
            settings.team = match parse_team(&settings.team) {
                None => "cobalt",
                Some(Team::Cobalt) => "ember",
                Some(Team::Ember) => "auto",
            }
            .into();
        }
        Action::Class => settings.class = class_of(&settings).next().name().to_lowercase(),
        Action::VolumeDown | Action::VolumeUp => {
            let step = if *action == Action::VolumeUp { 0.1 } else { -0.1 };
            settings.volume = ((settings.volume + step) * 10.0).round().clamp(0.0, 10.0) / 10.0;
            *volume = GlobalVolume::new(Volume::Linear(settings.volume));
        }
        Action::MusicDown | Action::MusicUp => {
            let step = if *action == Action::MusicUp { 0.1 } else { -0.1 };
            settings.music = ((settings.music + step) * 10.0).round().clamp(0.0, 10.0) / 10.0;
        }
        Action::MouseDown | Action::MouseUp => {
            let step = if *action == Action::MouseUp { 0.1 } else { -0.1 };
            settings.sensitivity =
                ((settings.sensitivity + step) * 10.0).round().clamp(MIN_SENSITIVITY * 10.0, MAX_SENSITIVITY * 10.0) / 10.0;
        }
        Action::Graphics => settings.graphics = settings.graphics().next().name().into(),
        Action::Shake => settings.shake = !settings.shake,
        Action::Deploy => {
            deploy.write(DeployRequest);
        }
    }
}

/// Deploy was clicked, or Enter pressed.
#[derive(Message)]
pub struct DeployRequest;

fn deploy_on_enter(
    keys: Res<ButtonInput<KeyCode>>,
    mut requests: ResMut<Messages<DeployRequest>>,
    name: Single<&EditableText, With<NameField>>,
    server: Single<&EditableText, (With<ServerField>, Without<NameField>)>,
    mut error: Single<&mut Text, With<ErrorText>>,
    mut settings: ResMut<Settings>,
    mut args: ResMut<Args>,
    mut class_choice: ResMut<ClassChoice>,
    mut next: ResMut<NextState<GameState>>,
) {
    let clicked = requests.drain().count() > 0;
    if !clicked && !keys.just_pressed(KeyCode::Enter) && !keys.just_pressed(KeyCode::NumpadEnter) {
        return;
    }
    let raw_name = name.value().to_string();
    let Some(clean_name) = sanitize_name(&raw_name) else {
        error.0 = "Pick a callsign first.".into();
        return;
    };
    let raw_server = server.value().to_string();
    let target = match crate::net::parse_server(&raw_server) {
        Ok(target) => target,
        Err(e) => {
            error.0 = e;
            return;
        }
    };

    settings.name = clean_name.clone();
    settings.server = raw_server.trim().to_string();
    // Scripted test runs mustn't overwrite the player's saved settings.
    if args.script.is_none() {
        settings.save();
    }

    args.name = Some(clean_name);
    args.server = Some(target.addr);
    args.server_host = target.host.clone();
    args.team = parse_team(&settings.team).map(|t| t.name().to_lowercase());
    class_choice.0 = Some(class_of(&settings));
    info!("Deploying to {target}");
    next.set(GameState::Playing);
}

/// A slow circle around the middle of the map behind the menu.
fn orbit_camera(time: Res<Time>, mut camera: Query<&mut Transform, With<FpsCamera>>) {
    let t = time.elapsed_secs() * 0.04;
    let centre = Vec3::new(0.0, shared::terrain::height(0.0, 0.0) + 6.0, 0.0);
    for mut transform in &mut camera {
        let eye = centre + Vec3::new(t.cos() * 110.0, 45.0, t.sin() * 110.0);
        *transform = Transform::from_translation(eye).looking_at(centre, Vec3::Y);
    }
}

/// `--script menu` (debug builds): type a name and deploy, as a player would.
#[cfg(all(debug_assertions, not(target_family = "wasm")))]
pub fn test_fill_and_deploy(
    time: Res<Time>,
    mut name: Query<&mut EditableText, With<NameField>>,
    mut step: Local<u8>,
    mut deploy: MessageWriter<DeployRequest>,
) {
    use bevy::text::TextEdit;
    let t = time.elapsed_secs();
    if *step == 0 && t > 1.0 {
        for mut field in &mut name {
            field.queue_edit(TextEdit::SelectAll);
            field.queue_edit(TextEdit::Insert("Test Pilot".into()));
        }
        *step = 1;
    } else if *step == 1 && t > 1.5 {
        deploy.write(DeployRequest);
        *step = 2;
    }
}

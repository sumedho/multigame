//! The HUD's look: the font, colours, translucent plates and bars, and scaling with the window.
//!
//! Everything is built from plain UI nodes (no image files): plates are dark translucent boxes
//! with a thin glowing edge, bars are a dim track with a coloured fill, and colour carries
//! meaning (cyan = you / ready, team colours = ownership, amber = warning, red = danger).

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

pub struct StylePlugin;

impl Plugin for StylePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, load_fonts).add_systems(Update, scale_with_window);
    }
}

/// Rajdhani (SIL Open Font License, see `fonts/OFL.txt`), cut down to Latin characters.
fn load_fonts(mut fonts: ResMut<Assets<Font>>, mut commands: Commands) {
    let handles = [
        fonts.add(Font::from_bytes(include_bytes!("../fonts/Rajdhani-Medium.ttf").to_vec())),
        fonts.add(Font::from_bytes(include_bytes!("../fonts/Rajdhani-SemiBold.ttf").to_vec())),
        fonts.add(Font::from_bytes(include_bytes!("../fonts/Rajdhani-Bold.ttf").to_vec())),
    ];
    // Keep them loaded (text refers to them by family name, which doesn't hold the asset).
    commands.insert_resource(HudFonts(handles));
}

#[derive(Resource)]
pub struct HudFonts(#[allow(dead_code)] [Handle<Font>; 3]);

/// The HUD is laid out for an 800-pixel-tall window and scaled to fit. The start menu may go
/// smaller than the HUD, since all of it has to fit.
fn scale_with_window(
    window: Query<&Window, With<PrimaryWindow>>,
    offscreen: Option<Res<crate::Offscreen>>,
    state: Res<State<crate::GameState>>,
    mut scale: ResMut<UiScale>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    // Screenshots and benchmarks draw into an image of their own size, not the (hidden) window.
    let height = if offscreen.is_some() { crate::offscreen_size()[1] as f32 } else { window.height() };
    let smallest = if *state.get() == crate::GameState::Menu { 0.45 } else { 0.75 };
    let s = (height / 800.0).clamp(smallest, 1.8);
    if (scale.0 - s).abs() > 0.01 {
        scale.0 = s;
    }
}

const FAMILY: &str = "Rajdhani";

/// Body text.
pub fn font(size: f32) -> TextFont {
    TextFont {
        font: bevy::text::FontSource::family(FAMILY),
        font_size: FontSize::Px(size),
        weight: FontWeight::SEMIBOLD,
        ..default()
    }
}

/// Numbers and headings.
pub fn bold(size: f32) -> TextFont {
    TextFont { weight: FontWeight::BOLD, ..font(size) }
}

/// Small labels.
pub fn light(size: f32) -> TextFont {
    TextFont { weight: FontWeight::MEDIUM, ..font(size) }
}

/// A tight drop shadow, so text stays readable over bright sky and terrain.
pub fn shadow() -> TextShadow {
    TextShadow { offset: Vec2::splat(1.5), color: Color::linear_rgba(0.0, 0.0, 0.0, 0.8) }
}

/// You, ready, friendly: the sci-fi cyan used across the game.
pub const ACCENT: Color = Color::srgb(0.35, 0.9, 1.0);
pub const WARN: Color = Color::srgb(1.0, 0.72, 0.22);
pub const DANGER: Color = Color::srgb(1.0, 0.3, 0.25);
pub const TEXT: Color = Color::srgb(0.93, 0.96, 1.0);
pub const MUTED: Color = Color::srgba(0.8, 0.88, 0.95, 0.6);
/// The dim part of a bar (what's missing).
pub const TRACK: Color = Color::srgba(1.0, 1.0, 1.0, 0.12);
pub const PLATE: Color = Color::srgba(0.02, 0.05, 0.08, 0.62);
pub const EDGE: Color = Color::srgba(0.35, 0.9, 1.0, 0.55);

/// A HUD panel's colours: dark and translucent, with a glowing edge (see [`plate_node`]).
pub fn plate() -> (BackgroundColor, BorderColor) {
    (BackgroundColor(PLATE), BorderColor::all(EDGE))
}

/// A key to press, drawn as a little key cap: `[G]`.
pub fn keycap(parent: &mut ChildSpawnerCommands, key: &str) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(5), px(0)),
                min_width: px(18),
                justify_content: JustifyContent::Center,
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BorderColor::all(MUTED),
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
        ))
        .with_child((Text::new(key), bold(14.0), TextColor(TEXT)));
}

/// The node for a plate with its glowing edge on `side` (e.g. `UiRect::left(px(3))`).
pub fn plate_node(edge: UiRect, padding: UiRect) -> Node {
    Node {
        border: edge,
        padding,
        border_radius: BorderRadius::all(px(4)),
        flex_direction: FlexDirection::Column,
        row_gap: px(4),
        ..default()
    }
}

/// A bar: a track `w` x `h` with a fill child (tagged with `fill`) that's resized to show a
/// value. Fills start full.
pub fn bar(parent: &mut ChildSpawnerCommands, w: Val, h: f32, color: Color, fill: impl Bundle) {
    parent
        .spawn((
            Node { width: w, height: px(h), border_radius: BorderRadius::all(px(1.5)), overflow: Overflow::clip(), ..default() },
            BackgroundColor(TRACK),
        ))
        .with_child((Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(color), fill));
}

/// Smoothly blend from `a` to `b` by `t` (0..1).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    a.mix(&b, t.clamp(0.0, 1.0))
}

//! Top left: the minimap. A top-down picture of the map (terrain, water and buildings, drawn
//! once at startup from the same data the game uses), centred on you and turning with you, with:
//!
//! - the control points, in their owner's colour;
//! - your teammates and your side's vehicles;
//! - enemies only when they're spotted (pinged) or have just fired;
//! - pings, in their colours.
//!
//! M switches between this close-up and the whole map (north up, you as an arrow).

use super::pings::{ActivePings, Follow, RecentShots, SHOT_SHOW_SECS, ping_color};
use super::style::*;
use crate::player::{LocalLook, LocalPlayer};
use avian3d::prelude as av;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use lightyear::prelude::PeerId;
use shared::conquest::{ControlPoint, POINT_COUNT, PointState, Team, points};
use shared::protocol::*;
use shared::vehicle::{Seated, Vehicle};

/// The minimap's size on screen.
const SIZE: f32 = 190.0;
/// Close-up: pixels per metre (about 135 m across).
const CLOSE_SCALE: f32 = 1.4;
/// Pixels in the map picture along each side.
const PICTURE: u32 = 256;
/// Dots to keep (soldiers, vehicles, shots).
const DOTS: usize = 64;

pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MapMode>()
            .add_systems(Update, (toggle_mode, update_minimap).chain().run_if(in_state(crate::GameState::Playing)));
    }
}

/// Close-up (turning with you) or the whole map (north up).
#[derive(Resource, Default, PartialEq)]
enum MapMode {
    #[default]
    Close,
    Whole,
}

#[derive(Component)]
struct Rotator;
#[derive(Component)]
struct MapPicture;
#[derive(Component)]
struct Me;
#[derive(Component)]
struct MapPoint(usize);
#[derive(Component)]
struct MapDot(usize);
#[derive(Component)]
struct MapPing(usize);
#[derive(Component)]
struct North;

/// The map, top-down: ground shaded by height and slope, roads, water, and the buildings.
fn picture() -> Image {
    let g = shared::terrain::grid();
    let half = shared::map::arena_half();
    let blocks = shared::movement::level_blocks();
    let mut data = Vec::with_capacity((PICTURE * PICTURE * 4) as usize);
    let step = 2.0 * half / PICTURE as f32;
    for pz in 0..PICTURE {
        for px in 0..PICTURE {
            let (x, z) = (-half + (px as f32 + 0.5) * step, -half + (pz as f32 + 0.5) * step);
            let h = g.height(x, z);
            // Light from the north-west, so hills read.
            let (dx, dz) = (g.height(x + 1.0, z) - g.height(x - 1.0, z), g.height(x, z + 1.0) - g.height(x, z - 1.0));
            let normal = Vec3::new(-dx, 2.0, -dz).normalize();
            let shade = 0.75 + 0.45 * normal.dot(Vec3::new(-0.5, 0.8, -0.5).normalize()).max(0.0);
            let [r, gr, b, _] = crate::world::ground_color(h, normal.y, 0.0);
            let mut c = Color::linear_rgb(r * shade, gr * shade, b * shade).to_srgba();
            // Roads, as painted on the ground (`ground.rs`).
            let on_road = shared::map::map().features.iter().any(|f| match f {
                shared::map::Feature::Road { points, width } => shared::terrain::path_distance(points, x, z).0 < width * 0.45,
                _ => false,
            });
            if on_road {
                let road = crate::look::look().road * shade;
                c = Srgba::rgb(road.x, road.y, road.z);
            }
            let depth = g.water_depth(x, z);
            let look = crate::look::look();
            // Beaches, and clear water in its own colours, on a map with those.
            if let Some(sea) = shared::map::map().terrain.sea_level.filter(|_| look.clear_water)
                && depth <= 0.0
                && h - sea < look.beach * 0.5
            {
                let sand = look.sand * shade * 0.9;
                c = Srgba::rgb(sand.x, sand.y, sand.z);
            }
            if depth > 0.0 {
                let [shallow, deep] = if look.clear_water {
                    look.water.map(|[r, g, b, _]| Srgba::rgb(r * 0.75, g * 0.75, b * 0.75))
                } else {
                    [Srgba::rgb(0.15, 0.42, 0.6), Srgba::rgb(0.05, 0.2, 0.38)]
                };
                let water = shallow.mix(&deep, (depth / (look.water_depth + 0.3)).min(1.0));
                c = water;
            }
            // Buildings: the highest block over this spot, lighter the taller.
            let top = blocks
                .iter()
                .filter(|bl| {
                    let a = bl.aabb();
                    x >= a.min.x && x <= a.max.x && z >= a.min.z && z <= a.max.z && a.max.y > h + 0.3
                })
                .map(|bl| bl.aabb().max.y - h)
                .fold(0.0f32, f32::max);
            if top > 0.0 {
                let v = 0.5 + (top / 8.0).min(1.0) * 0.3;
                c = Srgba::new(v, v, v * 0.98, 1.0);
            }
            data.extend(c.to_u8_array());
        }
    }
    Image::new(
        Extent3d { width: PICTURE, height: PICTURE, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub fn spawn(commands: &mut Commands, images: &mut Assets<Image>) {
    let image = images.add(picture());
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: px(30),
                left: px(12),
                width: px(SIZE),
                height: px(SIZE),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::all(px(6)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgb(0.08, 0.1, 0.12)),
            BorderColor::all(EDGE),
        ))
        .with_children(|frame| {
            frame
                .spawn((Rotator, Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() }, UiTransform::default()))
                .with_children(|rot| {
                    rot.spawn((MapPicture, Node { position_type: PositionType::Absolute, ..default() }, ImageNode::new(image)))
                        .with_children(|map| {
                            for i in 0..DOTS {
                                map.spawn((
                                    MapDot(i),
                                    Node { position_type: PositionType::Absolute, ..default() },
                                    UiTransform::default(),
                                    BackgroundColor(Color::NONE),
                                    BorderColor::all(Color::srgba(0.0, 0.0, 0.0, 0.6)),
                                    Visibility::Hidden,
                                ));
                            }
                            for i in 0..POINT_COUNT {
                                map.spawn((
                                    MapPoint(i),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        width: px(18),
                                        height: px(18),
                                        margin: UiRect { left: px(-9), top: px(-9), ..default() },
                                        border: UiRect::all(px(2)),
                                        border_radius: BorderRadius::MAX,
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        ..default()
                                    },
                                    UiTransform::default(),
                                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
                                    BorderColor::all(TEXT),
                                ))
                                .with_child((Text::new(points()[i].name.to_string()), bold(12.0), TextColor(TEXT)));
                            }
                            for i in 0..12 {
                                map.spawn((
                                    MapPing(i),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        width: px(11),
                                        height: px(11),
                                        margin: UiRect { left: px(-5.5), top: px(-5.5), ..default() },
                                        border: UiRect::all(px(2)),
                                        ..default()
                                    },
                                    UiTransform::default(),
                                    BorderColor::all(WARN),
                                    Visibility::Hidden,
                                ));
                            }
                            // You: a chevron pointing the way you face.
                            map.spawn((
                                Me,
                                Node {
                                    position_type: PositionType::Absolute,
                                    width: px(10),
                                    height: px(10),
                                    margin: UiRect { left: px(-5), top: px(-3), ..default() },
                                    border: UiRect { left: px(3), top: px(3), ..default() },
                                    ..default()
                                },
                                UiTransform::default(),
                                BorderColor::all(ACCENT),
                            ));
                        });
                });
            frame.spawn((
                North,
                Node { position_type: PositionType::Absolute, ..default() },
                Text::new("N"),
                bold(12.0),
                TextColor(MUTED),
                shadow(),
            ));
            frame.spawn((
                Node { position_type: PositionType::Absolute, right: px(5), bottom: px(3), ..default() },
                Text::new("M"),
                light(11.0),
                TextColor(MUTED),
            ));
        });
}

fn toggle_mode(keys: Res<ButtonInput<KeyCode>>, mut mode: ResMut<MapMode>) {
    if keys.just_pressed(KeyCode::KeyM) {
        *mode = if *mode == MapMode::Close { MapMode::Whole } else { MapMode::Close };
    }
}

type Soldier<'a> = (&'a PlayerId, &'a Position, &'a Team, &'a Health, Option<&'a Seated>, Has<LocalPlayer>);

fn update_minimap(
    mode: Res<MapMode>,
    look: Res<LocalLook>,
    local: Query<(&Position, &Team, Option<&Seated>), With<LocalPlayer>>,
    soldiers: Query<Soldier>,
    vehicles: Query<(Entity, &Vehicle, &av::Position)>,
    cps: Query<(&ControlPoint, &PointState)>,
    pings: Res<ActivePings>,
    shots: Res<RecentShots>,
    // Everything here moves nodes about (they all share `Node` / `UiTransform`), so one set.
    mut nodes: ParamSet<(
        Single<&mut Node, With<MapPicture>>,
        Query<(&MapDot, &mut Node, &mut UiTransform, &mut BackgroundColor, &mut Visibility)>,
        Query<(&MapPoint, &mut Node, &mut UiTransform, &mut BorderColor, &mut BackgroundColor)>,
        Query<(&MapPing, &mut Node, &mut UiTransform, &mut BorderColor, &mut Visibility)>,
        Single<(&mut Node, &mut UiTransform), With<Me>>,
        Single<&mut Node, With<North>>,
        Single<&mut UiTransform, With<Rotator>>,
    )>,
) {
    let Ok((me, my_team, my_seat)) = local.single() else {
        return;
    };
    let half = shared::map::arena_half();
    let (scale, turn) = match *mode {
        MapMode::Close => (CLOSE_SCALE, look.0.yaw),
        MapMode::Whole => (SIZE / (2.0 * half), 0.0),
    };
    // World (x, z) to a position on the map picture.
    let to_map = |p: Vec3| Vec2::new((p.x + half) * scale, (p.z + half) * scale);
    let here = to_map(me.0);
    {
        let mut picture = nodes.p0();
        picture.width = px(2.0 * half * scale);
        picture.height = px(2.0 * half * scale);
        (picture.left, picture.top) = match *mode {
            MapMode::Close => (px(SIZE / 2.0 - here.x), px(SIZE / 2.0 - here.y)),
            MapMode::Whole => (px(0.0), px(0.0)),
        };
    }
    nodes.p6().rotation = Rot2::radians(turn);
    let upright = Rot2::radians(-turn);

    // Dots: teammates, your side's vehicles, spotted enemies, enemies heard firing.
    let spotted: Vec<PeerId> = pings.0.iter().filter_map(|p| if let Follow::Player(peer) = p.follow { Some(peer) } else { None }).collect();
    let spotted_vehicles: Vec<Entity> = pings.0.iter().filter_map(|p| if let Follow::Vehicle(e) = p.follow { Some(e) } else { None }).collect();
    let crew = |v: Entity| soldiers.iter().find(|s| s.4.is_some_and(|seat| seat.vehicle == v)).map(|s| *s.2);
    let mut dots: Vec<(Vec3, Color, f32, bool)> = Vec::new();
    for (e, _, pos) in &vehicles {
        match crew(e) {
            Some(t) if t == *my_team => dots.push((pos.0, t.color(), 11.0, true)),
            Some(_) if spotted_vehicles.contains(&e) => dots.push((pos.0, DANGER, 11.0, true)),
            _ => {}
        }
    }
    for (id, pos, team, health, seated, is_me) in &soldiers {
        if is_me || !health.is_alive() || seated.is_some() {
            continue;
        }
        if team == my_team {
            dots.push((pos.0, team.color(), 7.0, false));
        } else if spotted.contains(&id.0) {
            dots.push((pos.0, DANGER, 8.0, false));
        }
    }
    for (peer, at, age) in &shots.0 {
        let enemy = soldiers.iter().find(|s| s.0.0 == *peer).is_some_and(|s| s.2 != my_team);
        if enemy {
            dots.push((*at, DANGER.with_alpha(1.0 - age / SHOT_SHOW_SECS), 6.0, false));
        }
    }
    for (dot, mut node, mut tf, mut bg, mut vis) in &mut nodes.p1() {
        let Some((at, color, size, square)) = dots.get(dot.0) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let p = to_map(*at);
        node.left = px(p.x - size / 2.0);
        node.top = px(p.y - size / 2.0);
        node.width = px(*size);
        node.height = px(*size);
        node.border = UiRect::all(px(1));
        node.border_radius = if *square { BorderRadius::all(px(2)) } else { BorderRadius::MAX };
        tf.rotation = upright;
        bg.0 = *color;
        vis.set_if_neq(Visibility::Inherited);
    }

    let mut owners = [None; POINT_COUNT];
    for (cp, st) in &cps {
        owners[cp.0 as usize] = st.owner;
    }
    for (point, mut node, mut tf, mut border, mut bg) in &mut nodes.p2() {
        let p = to_map(points()[point.0].pos);
        node.left = px(p.x);
        node.top = px(p.y);
        tf.rotation = upright;
        let c = owners[point.0].map_or(TEXT, |t| t.color());
        *border = BorderColor::all(c);
        bg.0 = owners[point.0].map_or(Color::srgba(0.0, 0.0, 0.0, 0.5), |t| t.color().with_alpha(0.45));
    }

    for (slot, mut node, mut tf, mut border, mut vis) in &mut nodes.p3() {
        let Some(ping) = pings.0.get(slot.0) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let p = to_map(ping.at);
        node.left = px(p.x);
        node.top = px(p.y);
        tf.rotation = Rot2::degrees(45.0) * upright;
        *border = BorderColor::all(ping_color(ping.kind));
        vis.set_if_neq(Visibility::Inherited);
    }

    {
        // You (in a vehicle, where the vehicle is).
        let at = my_seat.and_then(|s| vehicles.get(s.vehicle).ok()).map_or(me.0, |v| v.2.0);
        let p = to_map(at);
        let mut arrow = nodes.p4();
        arrow.0.left = px(p.x);
        arrow.0.top = px(p.y);
        // A chevron pointing up, turned to the way you're facing.
        arrow.1.rotation = Rot2::radians(-look.0.yaw) * Rot2::degrees(45.0);
    }

    // The N on the rim, where north (-Z) is.
    let mut north = nodes.p5();
    let dir = Rot2::radians(turn) * Vec2::new(0.0, -1.0);
    north.left = px(SIZE / 2.0 - 4.0 + dir.x * (SIZE / 2.0 - 12.0));
    north.top = px(SIZE / 2.0 - 9.0 + dir.y * (SIZE / 2.0 - 12.0));
}

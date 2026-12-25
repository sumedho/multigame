//! Client side of conquest: choosing where to respawn, switching team, and drawing control points.

use crate::models::{Models, Prop, TeamTint, UNLIT};
use crate::player::LocalPlayer;
use bevy::prelude::*;
use lightyear::connection::client::Connected;
use lightyear::prelude::*;
use shared::conquest::*;
use shared::protocol::{ChooseTeam, Health, Position, ReliableChannel};

/// Spawn choice and team switching. Runs headless too.
pub struct ConquestPlugin;

impl Plugin for ConquestPlugin {
    fn build(&self, app: &mut App) {
        let initial_class = app
            .world()
            .get_resource::<crate::Args>()
            .and_then(|a| a.class.as_deref())
            .and_then(|c| shared::classes::Class::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(c)));
        app.init_resource::<SpawnChoice>()
            .insert_resource(ClassChoice(initial_class))
            .add_systems(Update, (pick_spawn, pick_class, request_team).run_if(in_state(crate::GameState::Playing)));
    }
}

/// The class to respawn as (None = keep the current one). Q cycles it.
#[derive(Resource, Default)]
pub struct ClassChoice(pub Option<shared::classes::Class>);

fn pick_class(
    keys: Res<ButtonInput<KeyCode>>,
    local: Query<&shared::classes::Class, With<LocalPlayer>>,
    mut choice: ResMut<ClassChoice>,
) {
    if keys.just_pressed(KeyCode::KeyQ) {
        let current = choice.0.or_else(|| local.single().ok().copied()).unwrap_or_default();
        choice.0 = Some(current.next());
    }
}

/// Which control point to respawn at: 0 = automatic (your base), 1..=5 = A..E. Sent with every
/// input; the server uses it only if your team holds that point.
#[derive(Resource, Default)]
pub struct SpawnChoice(pub u8);

/// Number keys while dead (alive, 1 and 2 pick a weapon).
fn pick_spawn(keys: Res<ButtonInput<KeyCode>>, local: Query<&Health, With<LocalPlayer>>, mut choice: ResMut<SpawnChoice>) {
    if local.single().is_ok_and(|h| h.is_alive()) {
        return;
    }
    const KEYS: [KeyCode; 5] = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5];
    for (i, key) in KEYS.iter().enumerate() {
        if keys.just_pressed(*key) {
            choice.0 = i as u8 + 1;
        }
    }
}

/// T switches team; `--team` asks for one when we first connect.
fn request_team(
    keys: Res<ButtonInput<KeyCode>>,
    args: Res<crate::Args>,
    local: Query<&Team, With<LocalPlayer>>,
    mut senders: Query<&mut MessageSender<ChooseTeam>, (With<Client>, With<Connected>)>,
    mut asked_initial: Local<bool>,
) {
    let Ok(current) = local.single() else {
        return;
    };
    let wanted = if !*asked_initial {
        *asked_initial = true;
        args.team.as_deref().and_then(parse_team).filter(|t| t != current)
    } else if keys.just_pressed(KeyCode::KeyT) {
        Some(current.other())
    } else {
        None
    };
    if let Some(team) = wanted {
        for mut sender in &mut senders {
            info!("Asking to join {}", team.name());
            sender.send::<ReliableChannel>(ChooseTeam(team));
        }
    }
}

pub fn parse_team(s: &str) -> Option<Team> {
    match s.to_ascii_lowercase().as_str() {
        "cobalt" => Some(Team::Cobalt),
        "ember" => Some(Team::Ember),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Visuals
// ---------------------------------------------------------------------------------------------

/// Control point flags and markers over teammates. Windowed clients only.
pub struct ConquestViewPlugin;

impl Plugin for ConquestViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_assets)
            .add_systems(Update, (update_flags, update_teammate_markers))
            .add_observer(build_flag);
    }
}

#[derive(Resource)]
struct FlagAssets {
    team_glow: [Handle<StandardMaterial>; 2],
    neutral_glow: Handle<StandardMaterial>,
    marker_mesh: Handle<Mesh>,
}

#[derive(Component)]
struct Banner;
#[derive(Component)]
struct Mast;
#[derive(Component)]
struct ZoneRing;
/// A glowing ball on top of the pole in the owner's colour, visible from across the map.
#[derive(Component)]
struct Beacon;
#[derive(Component)]
struct TeammateMarker;

/// (As in art/props.py.)
const POLE_HEIGHT: f32 = 7.0;
/// The banner of a point nobody's ahead on.
const NEUTRAL: Color = Color::srgb(0.85, 0.85, 0.85);

fn init_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let glow = |m: &mut Assets<StandardMaterial>, c: Color| {
        let l = LinearRgba::from(c);
        m.add(StandardMaterial { base_color: c, emissive: l * 3.0, unlit: true, ..default() })
    };
    commands.insert_resource(FlagAssets {
        team_glow: [glow(&mut materials, Team::Cobalt.color()), glow(&mut materials, Team::Ember.color())],
        neutral_glow: glow(&mut materials, NEUTRAL),
        marker_mesh: meshes.add(Sphere::new(0.12).mesh().ico(0).unwrap()),
    });
}

/// A control point: a pole with a banner that rises as its team's hold grows, a ring marking the
/// zone, and a base that lights up for its owner.
fn build_flag(
    trigger: On<Add<ControlPoint>>,
    points: Query<&ControlPoint>,
    assets: Res<FlagAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let Ok(cp) = points.get(trigger.entity) else {
        return;
    };
    let def = cp.def();
    // Flags stand on the ground, or on top of something (the tower's roof) if the map says so.
    let base_y = def.flag_height;
    commands
        .entity(trigger.entity)
        .insert((Transform::from_translation(def.pos + Vec3::Y * base_y), Visibility::default()))
        .with_children(|p| {
            p.spawn((Mast, models.prop(Prop::Flag), TeamTint(UNLIT), Transform::default()));
            p.spawn((Banner, models.prop(Prop::Banner), TeamTint(NEUTRAL), Transform::from_xyz(0.0, POLE_HEIGHT - 0.8, 0.0)));
            p.spawn((
                Beacon,
                Mesh3d(meshes.add(Sphere::new(0.45).mesh().ico(1).unwrap())),
                MeshMaterial3d(assets.neutral_glow.clone()),
                Transform::from_xyz(0.0, POLE_HEIGHT + 0.3, 0.0),
            ));
        });
    // The zone ring sits on the ground even for the tower.
    commands.spawn((
        ZoneRing,
        ChildOf(trigger.entity),
        Mesh3d(meshes.add(Torus::new(def.radius - 0.12, def.radius).mesh().major_resolution(96).minor_resolution(8))),
        MeshMaterial3d(assets.neutral_glow.clone()),
        Transform::from_xyz(0.0, 0.03 - base_y, 0.0),
    ));
}

fn update_flags(
    points: Query<(&PointState, &Children), Changed<PointState>>,
    mut banners: Query<(&mut Transform, &mut TeamTint), With<Banner>>,
    mut masts: Query<&mut TeamTint, (With<Mast>, Without<Banner>)>,
    mut rings: Query<&mut MeshMaterial3d<StandardMaterial>, Or<(With<ZoneRing>, With<Beacon>)>>,
    assets: Res<FlagAssets>,
) {
    for (state, children) in &points {
        // The banner shows whichever team is ahead on this point, raised by how far ahead.
        let leader = if state.capture < 0.0 { Some(Team::Cobalt) } else if state.capture > 0.0 { Some(Team::Ember) } else { None };
        let height = 1.2 + (POLE_HEIGHT - 2.0) * state.capture.abs();
        for child in children.iter() {
            if let Ok((mut t, mut tint)) = banners.get_mut(child) {
                t.translation.y = height;
                tint.set_if_neq(TeamTint(leader.map_or(NEUTRAL, |l| l.color())));
            }
            if let Ok(mut tint) = masts.get_mut(child) {
                tint.set_if_neq(TeamTint(state.owner.map_or(UNLIT, |o| o.color())));
            }
            if let Ok(mut mat) = rings.get_mut(child) {
                mat.0 = state.owner.map_or(assets.neutral_glow.clone(), |o| assets.team_glow[o.index()].clone());
            }
        }
    }
}

/// A small glowing dot over each teammate's head, so friend and foe are easy to tell apart.
fn update_teammate_markers(
    local: Query<&Team, With<LocalPlayer>>,
    others: Query<(Entity, &Team, Option<&Children>), (With<Interpolated>, With<Position>, With<Health>)>,
    markers: Query<(), With<TeammateMarker>>,
    assets: Res<FlagAssets>,
    mut commands: Commands,
) {
    let Ok(my_team) = local.single() else {
        return;
    };
    for (entity, team, children) in &others {
        let marker = children.and_then(|c| c.iter().find(|c| markers.contains(*c)));
        match (team == my_team, marker) {
            (true, None) => {
                commands.spawn((
                    TeammateMarker,
                    ChildOf(entity),
                    Mesh3d(assets.marker_mesh.clone()),
                    MeshMaterial3d(assets.team_glow[team.index()].clone()),
                    Transform::from_xyz(0.0, 2.3, 0.0),
                ));
            }
            (false, Some(m)) => commands.entity(m).despawn(),
            _ => {}
        }
    }
}

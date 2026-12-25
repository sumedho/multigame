//! How supplies look: ammo crates and vehicle pads (lit in the colour of the team they serve),
//! health packs (spinning, hidden while taken) and dropped ammo pouches. The rules are in
//! `shared::supply`.

use crate::models::{Models, Prop, TeamTint, UNLIT};
use bevy::prelude::*;
use shared::conquest::{ControlPoint, PointState};
use shared::map::SupplyKind;
use shared::protocol::Position;
use shared::supply::{AmmoPouch, SupplyState, supplies};

pub struct SuppliesViewPlugin;

impl Plugin for SuppliesViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_supplies)
            .add_systems(Update, (light_by_holder, show_medkits, spin, place_pouches))
            .add_observer(pouch_model);
    }
}

/// Supply `.0`, lit in the colour of the team it serves (a crate's band, a pad's ring).
#[derive(Component)]
struct HolderLight(usize);

/// Health pack `.0` (hidden while it's taken).
#[derive(Component)]
struct MedkitView(usize);

/// Turns slowly and bobs (health packs, pouches).
#[derive(Component)]
struct Spin {
    base_y: f32,
    phase: f32,
}

fn spawn_supplies(mut commands: Commands, models: Res<Models>) {
    for (i, s) in supplies().iter().enumerate() {
        let at = s.pos;
        match s.kind {
            SupplyKind::Ammo => {
                commands.spawn((Name::new("Ammo crate"), HolderLight(i), models.prop(Prop::AmmoCrate), TeamTint(UNLIT), Transform::from_translation(at)));
            }
            SupplyKind::Medkit | SupplyKind::BigMedkit => {
                let size = if s.kind == SupplyKind::BigMedkit { 1.35 } else { 1.0 };
                let base_y = at.y + 0.45 * size;
                commands.spawn((
                    Name::new("Health pack"),
                    MedkitView(i),
                    Spin { base_y, phase: i as f32 },
                    models.prop(Prop::Medkit),
                    Transform::from_translation(at.with_y(base_y)).with_scale(Vec3::splat(size)),
                    Visibility::default(),
                ));
            }
            SupplyKind::Pad => {
                commands.spawn((Name::new("Vehicle pad"), HolderLight(i), models.prop(Prop::Pad), TeamTint(UNLIT), Transform::from_translation(at)));
            }
        }
    }
}

/// Crates and pads glow in the colour of the team holding their point.
fn light_by_holder(points: Query<(&ControlPoint, &PointState), Changed<PointState>>, mut lights: Query<(&HolderLight, &mut TeamTint)>) {
    for (cp, state) in &points {
        for (light, mut tint) in &mut lights {
            if supplies()[light.0].point == cp.0 as usize {
                tint.set_if_neq(TeamTint(state.owner.map_or(UNLIT, |t| t.color())));
            }
        }
    }
}

fn show_medkits(state: Query<&SupplyState, Changed<SupplyState>>, mut packs: Query<(&MedkitView, &mut Visibility)>) {
    let Ok(state) = state.single() else {
        return;
    };
    for (pack, mut vis) in &mut packs {
        *vis = if state.is_taken(pack.0) { Visibility::Hidden } else { Visibility::Inherited };
    }
}

fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform), Without<AmmoPouch>>) {
    let t = time.elapsed_secs();
    for (spin, mut tf) in &mut q {
        tf.rotation = Quat::from_rotation_y(t * 1.2 + spin.phase);
        tf.translation.y = spin.base_y + (t * 2.0 + spin.phase).sin() * 0.08;
    }
}

fn pouch_model(trigger: On<Add<AmmoPouch>>, models: Res<Models>, mut commands: Commands) {
    commands.entity(trigger.entity).insert((
        models.prop(Prop::Pouch),
        Transform::default(),
        Visibility::default(),
    ));
}

/// Pouches lie where the server put them, turning slowly so they catch the eye.
fn place_pouches(time: Res<Time>, mut q: Query<(Entity, &Position, &mut Transform), With<AmmoPouch>>) {
    let t = time.elapsed_secs();
    for (e, pos, mut tf) in &mut q {
        let phase = (e.index_u32() % 17) as f32;
        tf.translation = pos.0 + Vec3::Y * (0.25 + (t * 2.5 + phase).sin() * 0.05);
        tf.rotation = Quat::from_rotation_y(t * 1.5 + phase);
    }
}

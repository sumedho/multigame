//! How the match is going, for everything that tells its story: the fleets, the weather, the music,
//! the announcer and the results all follow [`Story`]. Also the two moments the camera's taken out
//! of your hands: the end of a round, when it goes up to watch the loser's flagship fall, and your
//! death, when it stands back from your body and turns to where the shot came from (move the mouse
//! and you have it back). Cosmetic only.

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use shared::conquest::{MatchState, ROUND_RESTART_SECS, Team};
use shared::movement::EYE_HEIGHT;
use shared::protocol::{Health, Position};
use shared::vehicle::Seated;

use crate::player::{CameraPlacement, FpsCamera, LocalPlayer};

pub struct StoryPlugin;

impl Plugin for StoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Story>()
            .init_resource::<LastDeath>()
            .add_systems(PreUpdate, follow_match)
            .add_systems(Update, ending_lens.after(crate::player::aim_down_sights).run_if(in_state(crate::GameState::Playing)))
            .add_systems(
                PostUpdate,
                (death_camera, ending_camera)
                    .chain()
                    .in_set(AfterCameraPlacement)
                    .after(CameraPlacement)
                    .run_if(in_state(crate::GameState::Playing)),
            )
            .configure_sets(PostUpdate, AfterCameraPlacement.before(TransformSystems::Propagate));
    }
}

/// Where the camera's moved for the story, once it's been put where you are.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AfterCameraPlacement;

#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct Story {
    /// 0 as a round starts, 1 when somebody's out of tickets.
    pub tension: f32,
    /// Somebody's nearly out of tickets.
    pub last_push: bool,
    /// Who lost, once it's over, and for how long it has been (s).
    pub loser: Option<Team>,
    pub over: f32,
    /// Since the round started, or we joined it (s).
    pub since_start: f32,
}

impl Story {
    /// The camera's off watching the end of the round.
    pub fn watching(&self) -> bool {
        self.loser.is_some() && self.over > LEAVES_YOU
    }
}

fn follow_match(time: Res<Time>, state: Query<&MatchState>, mut story: ResMut<Story>) {
    let Some(m) = state.iter().next() else {
        story.set_if_neq(Story::default());
        return;
    };
    let dt = time.delta_secs();
    story.tension = m.tension();
    story.last_push = m.last_push();
    let loser = m.winner.map(Team::other);
    if story.loser.is_some() != loser.is_some() {
        (story.over, story.since_start) = (0.0, 0.0);
    }
    story.loser = loser;
    story.since_start += dt;
    if loser.is_some() {
        // By the server's countdown (we may have joined half way through), smoothly.
        let there = ROUND_RESTART_SECS - m.restart_in as f32 / shared::FIXED_TIMESTEP_HZ as f32;
        story.over += dt;
        if (story.over - there).abs() > 0.5 {
            story.over = there;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The end of a round
// ---------------------------------------------------------------------------------------------

/// Seconds after the round's won: the camera leaves you, and it's got to where it's going.
const LEAVES_YOU: f32 = 0.9;
const ARRIVES: f32 = 3.0;
/// A longer lens, to see the ship by (degrees).
const LENS: f32 = 27.0;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Somewhere above `from` with a clear view of `to`, and whether the way up there is clear too.
fn lookout(from: Vec3, to: Vec3) -> (Vec3, bool) {
    let rubble = &shared::level::NO_RUBBLE;
    let clear = |a: Vec3, b: Vec3| shared::weapon::level_hit(a, b, rubble).is_none();
    let up = |h: f32| from.with_y(from.y.max(shared::terrain::height_at(from)) + h);
    // (Of where it falls to, too, not only where it hangs.)
    let sees = |p: Vec3| [0.0, 150.0].into_iter().all(|down| clear(p, p + (to - Vec3::Y * down - p).normalize_or_zero() * 260.0));
    let at = [7.0, 12.0, 18.0, 26.0, 36.0].into_iter().map(up).find(|p| sees(*p) && clear(*p, *p + Vec3::Y * 20.0));
    let at = at.unwrap_or(up(50.0));
    (at, clear(from, at))
}

/// Up and away to watch the loser's flagship go down.
fn ending_camera(
    story: Res<Story>,
    mut lookout_at: Local<Option<(Vec3, bool)>>,
    mut transform: Single<&mut Transform, With<FpsCamera>>,
) {
    let Some(loser) = story.loser.filter(|_| story.watching()) else {
        *lookout_at = None;
        return;
    };
    let ship = crate::fleet::dying_flagship(loser, story.over);
    let whole = crate::fleet::dying_flagship(loser, 0.0);
    let (at, clear) = *lookout_at.get_or_insert_with(|| lookout(transform.translation, whole));
    // (If there's a roof in the way it cuts there, rather than fly through it.)
    let k = if clear { smooth((story.over - LEAVES_YOU) / (ARRIVES - LEAVES_YOU)) } else { 1.0 };
    let drift = (whole - at).cross(Vec3::Y).normalize_or_zero() * 0.35 * (story.over - LEAVES_YOU);
    let eye = at + drift;
    // Follows it down only so far, and holds it in the upper half, over the results.
    let watch = whole.lerp(ship, 0.55) - Vec3::Y * 42.0 * smooth((story.over - 5.5) / 2.5);
    let there = Transform::from_translation(eye).looking_at(watch, Vec3::Y);
    transform.translation = transform.translation.lerp(there.translation, k);
    transform.rotation = transform.rotation.slerp(there.rotation, k);
}

/// (In `Update`: the camera works out its projection early in `PostUpdate`.)
fn ending_lens(story: Res<Story>, mut projection: Single<&mut Projection, With<FpsCamera>>) {
    if story.watching()
        && let Projection::Perspective(p) = &mut **projection
    {
        p.fov += (LENS.to_radians() - p.fov) * smooth((story.over - LEAVES_YOU) / (ARRIVES - LEAVES_YOU));
    }
}

// ---------------------------------------------------------------------------------------------
// Your death
// ---------------------------------------------------------------------------------------------

/// Who killed you last (the HUD reads the kill feed and fills this in).
#[derive(Resource, Default, Clone)]
pub struct LastDeath {
    /// When (`Time::elapsed_secs`).
    pub when: f32,
    /// Where the killer's feet were, if somebody else did it.
    pub killer_at: Option<Vec3>,
}

/// Seconds after you die: the view starts to turn to your killer, and it's on them.
const TURNS: f32 = 0.35;
const TURNED: f32 = 1.0;
/// Older than this, it's not about this death.
const STALE: f32 = 6.0;

/// The camera stands back from your body and turns to where it came from.
fn death_camera(
    time: Res<Time>,
    motion: Res<AccumulatedMouseMotion>,
    death: Res<LastDeath>,
    local: Query<(&Position, &Health, Has<Seated>), With<LocalPlayer>>,
    rubble: Query<&shared::level::Rubble>,
    mut dead_for: Local<f32>,
    mut yours: Local<f32>,
    mut camera: Single<&mut Transform, With<FpsCamera>>,
) {
    let Ok((pos, health, seated)) = local.single() else {
        return;
    };
    if health.is_alive() || seated {
        (*dead_for, *yours) = (0.0, 0.0);
        return;
    }
    let dt = time.delta_secs();
    *dead_for += dt;
    let Some(killer) = death.killer_at.filter(|_| time.elapsed_secs() - death.when < STALE) else {
        return;
    };
    // Move the mouse and the view's yours again.
    if motion.delta.length() > 3.0 {
        *yours = 0.001_f32.max(*yours);
    }
    if *yours > 0.0 {
        *yours = (*yours + dt / 0.3).min(1.0);
    }
    let k = smooth((*dead_for - TURNS) / (TURNED - TURNS)) * (1.0 - *yours);
    let head = pos.0 + Vec3::Y * EYE_HEIGHT;
    let chest = killer + Vec3::Y * 1.1;
    let away = (head - chest).with_y(0.0).normalize_or(Vec3::Z);
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    // (To one side, so your body's beside the death screen, not behind it.)
    let aside = away.cross(Vec3::Y);
    let eye = stand_back(head, away * 3.4 - aside * 2.6 + Vec3::Y * 0.9, rubble);
    let back = smooth(*dead_for / 0.5);
    camera.translation = camera.translation.lerp(eye, back);
    let there = Transform::from_translation(eye).looking_at(chest, Vec3::Y);
    let level = Quat::from_rotation_arc(*camera.right(), camera.right().with_y(0.0).normalize_or(Vec3::X)) * camera.rotation;
    camera.rotation = camera.rotation.slerp(level, back).slerp(there.rotation, k);
}

/// `by` from `head`, or as far that way as there's room for.
fn stand_back(head: Vec3, by: Vec3, rubble: &shared::level::Rubble) -> Vec3 {
    let room = shared::weapon::level_hit(head, head + by, rubble).unwrap_or(1.0);
    let at = head + by * if room < 1.0 { (room - 0.12).max(0.0) } else { 1.0 };
    at.with_y(at.y.max(shared::terrain::height_at(at) + 0.4))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From anywhere you might be when a round ends, there's somewhere to watch from.
    #[test]
    fn theres_a_view_of_the_end_from_everywhere() {
        let ship = crate::fleet::dying_flagship(Team::Cobalt, 0.0);
        for p in shared::conquest::points() {
            let head = p.pos + Vec3::Y * EYE_HEIGHT;
            let (at, _) = lookout(head, ship);
            assert!(at.y > head.y && at.y - head.y < 51.0);
            assert!(shared::weapon::level_hit(at, at + (ship - at).normalize() * 200.0, &shared::level::NO_RUBBLE).is_none(), "{}", p.name);
        }
    }

    #[test]
    fn the_death_camera_stays_out_of_the_ground() {
        let head = shared::map::test_range() + Vec3::Y * EYE_HEIGHT;
        let eye = stand_back(head, Vec3::new(3.0, -6.0, 0.0), &shared::level::NO_RUBBLE);
        assert!(eye.y >= shared::terrain::height_at(eye) + 0.39);
        let open = stand_back(head, Vec3::new(3.0, 1.0, 0.0), &shared::level::NO_RUBBLE);
        assert!((open - head).length() > 3.0);
    }
}

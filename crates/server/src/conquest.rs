//! Server side of conquest (rules in `shared::conquest`): control points, capturing, ticket bleed,
//! the end of a round and the start of the next, team assignment and team switching.

use crate::combat::{CombatSystems, ResolveDamage};
use crate::events::{EventLog, GameEvent, peer_name};
use bevy::prelude::*;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::conquest::*;
use shared::protocol::*;
use shared::vehicle::Seated;

#[derive(Resource, Clone, Debug)]
pub struct ConquestSettings {
    pub tickets: u16,
}

impl Default for ConquestSettings {
    fn default() -> Self {
        Self { tickets: DEFAULT_TICKETS }
    }
}

/// Set for one tick when a new round starts, so other modules can reset (e.g. vehicles). It's
/// raised in [`RoundFlow`] and lowered there again next tick, so whatever reads it must run
/// after that set (or it may miss it: unordered systems can run in either order).
#[derive(Resource, Default)]
pub struct RoundRestarted(pub bool);

/// Set to start a new round straight away (the admin page's "Restart round"), whatever the
/// score. Lowered again when the round restarts.
#[derive(Resource, Default)]
pub struct NewRoundNow(pub bool);

/// Ending a round and starting the next.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct RoundFlow;

pub struct ConquestPlugin;

impl Plugin for ConquestPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ConquestSettings>()
            .init_resource::<RoundRestarted>()
            .init_resource::<NewRoundNow>()
            .add_systems(Startup, spawn_conquest)
            // Messages must be read every frame (unread ones are dropped at the end of the frame,
            // and not every frame has a fixed tick), so this is in Update, not FixedUpdate.
            .add_systems(Update, choose_team)
            .add_systems(
                FixedUpdate,
                (
                    (capture_points, bleed_tickets).chain().after(CombatSystems).before(ResolveDamage),
                    round_flow.after(ResolveDamage).in_set(RoundFlow),
                ),
            );
    }
}

/// Ticks each team has been bleeding since it last lost a ticket to it.
#[derive(Resource, Default)]
struct BleedTimer([u32; 2]);

fn spawn_conquest(mut commands: Commands, settings: Res<ConquestSettings>) {
    for (i, def) in points().iter().enumerate() {
        commands.spawn((
            Name::new(format!("Point {}", def.name)),
            ControlPoint(i as u8),
            PointState::initial(def),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
    commands.spawn((
        Name::new("Match"),
        MatchState::new(settings.tickets),
        shared::map::MapName(shared::map::selected().to_string()),
        shared::level::Rubble::default(),
        shared::supply::SupplyState::default(),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.init_resource::<BleedTimer>();
}

/// The team a new player should join: whichever has fewer players.
pub fn pick_team(world: &mut World) -> Team {
    let mut q = world.query::<&Team>();
    let mut counts = [0u32; 2];
    for t in q.iter(world) {
        counts[t.index()] += 1;
    }
    smaller_team(counts)
}

/// Where to respawn. `choice` 1..=5 picks a point; it has to be one the team holds that isn't
/// under attack (see [`spawnable`]) and has no enemy within [`SPAWN_CLEAR_RADIUS`] of it. If it
/// isn't, the nearest one that is; with no choice (0), the base.
pub fn spawn_position(team: Team, choice: u8, spawnable: &[Option<Team>; POINT_COUNT], seed: u64, enemies: &[Vec3]) -> Vec3 {
    let defs = points();
    let clear = |i: usize| {
        defs[i].home.is_some() || !enemies.iter().any(|e| (*e - defs[i].pos).with_y(0.0).length() < SPAWN_CLEAR_RADIUS)
    };
    let ok = |i: usize| spawnable[i] == Some(team) && clear(i);
    let point = match (choice as usize).checked_sub(1).filter(|&i| i < POINT_COUNT) {
        Some(i) if ok(i) => i,
        Some(i) => (0..POINT_COUNT)
            .filter(|&j| ok(j))
            .min_by(|&a, &b| defs[a].pos.distance(defs[i].pos).total_cmp(&defs[b].pos.distance(defs[i].pos)))
            .unwrap_or(home_point(team)),
        None => home_point(team),
    };
    // The spot round the point that's out of the enemy's sight.
    shared::conquest::spawn_spot_safe(&defs[point], seed, enemies)
}

/// Who can spawn at each point: its owner, unless enemies are in the zone. A base is always open
/// to its team.
pub fn spawnable(points: &Query<(&ControlPoint, &PointState)>) -> [Option<Team>; POINT_COUNT] {
    let mut out = [None; POINT_COUNT];
    for (cp, state) in points {
        let home = cp.def().home.is_some();
        out[cp.0 as usize] = state.owner.filter(|_| home || !state.attacked);
    }
    out
}

/// Current owner of each point, in order A..E.
pub fn owners(points: &Query<(&ControlPoint, &PointState)>) -> [Option<Team>; POINT_COUNT] {
    let mut out = [None; POINT_COUNT];
    for (cp, state) in points {
        out[cp.0 as usize] = state.owner;
    }
    out
}

fn capture_points(
    mut points: Query<(&ControlPoint, &mut PointState)>,
    players: Query<(Entity, &Position, &Health, &Team)>,
    matches: Query<&MatchState>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut awards: ResMut<crate::score::Awards>,
) {
    if matches.iter().next().is_some_and(|m| !m.live()) {
        return;
    }
    let dt = 1.0 / shared::FIXED_TIMESTEP_HZ as f32;
    for (cp, mut state) in &mut points {
        let def = cp.def();
        let mut present = [0u32; 2];
        for (_, pos, health, team) in &players {
            if health.is_alive() && in_zone(&def, pos.0) {
                present[team.index()] += 1;
            }
        }
        // Points for everyone of a team who's on the point when it changes hands.
        let mut reward = |team: Team, reason: ScoreReason| {
            for (e, pos, health, t) in &players {
                if *t == team && health.is_alive() && in_zone(&def, pos.0) {
                    awards.0.push((e, reason));
                }
            }
        };
        let before = *state;
        let mut next = before;
        let change = step_capture(&def, &mut next, present, dt);
        // Only write when something changed, so it's only replicated then.
        if next != before {
            *state = next;
        }
        match change {
            Some(CaptureChange::Captured { by }) => {
                info!("{} captured {}", by.name(), def.name);
                log.push(timeline.tick(), GameEvent::PointCaptured { point: def.name, team: by });
                reward(by, ScoreReason::Capture);
            }
            Some(CaptureChange::Neutralized { lost_by }) => {
                info!("{} lost {}", lost_by.name(), def.name);
                log.push(timeline.tick(), GameEvent::PointNeutralized { point: def.name, lost_by });
                reward(lost_by.other(), ScoreReason::Neutralise);
            }
            None => {}
        }
    }
}

fn bleed_tickets(
    mut timer: ResMut<BleedTimer>,
    points: Query<(&ControlPoint, &PointState)>,
    mut matches: Query<&mut MatchState>,
) {
    let Ok(mut m) = matches.single_mut() else {
        return;
    };
    if !m.live() {
        return;
    }
    // Only the points that can be taken count (not the bases).
    let mut owned = [0u32; 2];
    let mut contested = 0;
    for (point, state) in &points {
        if point.def().home.is_some() {
            continue;
        }
        contested += 1;
        if let Some(t) = state.owner {
            owned[t.index()] += 1;
        }
    }
    let intervals = bleed_interval(owned, contested);
    for team in Team::BOTH {
        let i = team.index();
        match intervals[i] {
            Some(secs) => {
                timer.0[i] += 1;
                if timer.0[i] >= (secs * shared::FIXED_TIMESTEP_HZ as f32) as u32 {
                    timer.0[i] = 0;
                    m.lose_tickets(team, 1);
                }
            }
            None => timer.0[i] = 0,
        }
    }
}

/// Announce the end of a round, count down, then reset everything for the next one.
fn round_flow(
    mut matches: Query<(&mut MatchState, &mut shared::level::Rubble, &mut shared::supply::SupplyState)>,
    mut block_health: ResMut<crate::combat::BlockHealth>,
    mut medkits: ResMut<crate::supplies::MedkitTimers>,
    pouches: Query<Entity, With<crate::supplies::Pouch>>,
    mut announced: Local<bool>,
    mut points: Query<(&ControlPoint, &mut PointState)>,
    mut players: Query<(Entity, &mut Health, &mut Score)>,
    mut timer: ResMut<BleedTimer>,
    mut restarted: ResMut<RoundRestarted>,
    mut now: ResMut<NewRoundNow>,
    settings: Res<ConquestSettings>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    restarted.0 = false;
    let Ok((mut m, mut rubble, mut supplies)) = matches.single_mut() else {
        return;
    };
    if std::mem::take(&mut now.0) {
        info!("Round restarted by the admin ({} - {})", m.tickets[0], m.tickets[1]);
    } else {
        let Some(winner) = m.winner else {
            *announced = false;
            return;
        };
        if !*announced {
            *announced = true;
            info!("Round over: {} wins ({} - {})", winner.name(), m.tickets[0], m.tickets[1]);
            log.push(timeline.tick(), GameEvent::RoundEnded { winner, tickets: m.tickets });
        }
        m.restart_in = m.restart_in.saturating_sub(1);
        if m.restart_in > 0 {
            return;
        }
    }
    *announced = false;

    // New round: fresh tickets and points, scores cleared, everyone respawns at home.
    *m = MatchState::new(settings.tickets);
    // Everything that was blown up is standing again.
    rubble.clear();
    *block_health = crate::combat::BlockHealth::default();
    // Every health pack back; dropped pouches gone.
    crate::supplies::reset(&mut supplies, &mut medkits);
    for e in &pouches {
        commands.entity(e).despawn();
    }
    for (cp, mut state) in &mut points {
        *state = PointState::initial(&cp.def());
    }
    for (e, mut health, mut score) in &mut players {
        *score = Score::default();
        *health = Health { hp: 0, respawn_in: 1 };
        commands.entity(e).remove::<Seated>();
    }
    timer.0 = [0; 2];
    restarted.0 = true;
    info!("New round");
    log.push(timeline.tick(), GameEvent::RoundStarted);
}

/// Clients ask to switch team with a `ChooseTeam` message (the T key, or `--team`).
fn choose_team(
    mut links: Query<(Entity, &mut MessageReceiver<ChooseTeam>), With<ClientOf>>,
    mut players: Query<(Entity, &ControlledBy, &PlayerId, &mut Team, &mut Health, &mut PlayerColor)>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    for (link, mut receiver) in &mut links {
        for ChooseTeam(wanted) in receiver.receive() {
            for (player, controlled, id, mut team, mut health, mut color) in &mut players {
                if controlled.owner != link || *team == wanted {
                    continue;
                }
                *team = wanted;
                color.0 = wanted.player_color(id.0.to_bits());
                // Respawn at the new team's base straight away (no ticket cost).
                *health = Health { hp: 0, respawn_in: 1 };
                commands.entity(player).remove::<Seated>();
                log.push(timeline.tick(), GameEvent::TeamChanged { peer: peer_name(id.0), team: wanted });
            }
        }
    }
}

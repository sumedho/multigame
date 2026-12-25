//! Score: points for what helps the team, not only kills. Systems queue [`Awards`]; one place
//! adds them to the player's [`Score`] and tells their client (for the "+100 KILL" line).

use crate::combat::ResolveDamage;
use crate::events::{EventLog, GameEvent, peer_name};
use bevy::prelude::*;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::protocol::*;
use std::collections::HashMap;

pub struct ScorePlugin;

impl Plugin for ScorePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Awards>()
            .init_resource::<Assists>()
            .init_resource::<Support>()
            .add_systems(FixedUpdate, grant_awards.after(ResolveDamage));
    }
}

/// Points earned this tick, to be granted: (who, what for).
#[derive(Resource, Default)]
pub struct Awards(pub Vec<(Entity, ScoreReason)>);

/// Who has hurt each player lately: victim -> (attacker, damage, tick). For assists.
#[derive(Resource, Default)]
pub struct Assists(HashMap<Entity, Vec<(Entity, u16, u32)>>);

/// Damage that counts towards an assist: at least this much, within this many ticks of the kill.
const ASSIST_DAMAGE: u16 = 30;
const ASSIST_TICKS: u32 = 64 * 10;

impl Assists {
    pub fn hurt(&mut self, victim: Entity, attacker: Entity, damage: u16, tick: u32) {
        self.0.entry(victim).or_default().push((attacker, damage, tick));
    }

    /// The victim died (to `killer`): everyone else who did enough of the work, lately.
    pub fn on_kill(&mut self, victim: Entity, killer: Entity, tick: u32) -> Vec<Entity> {
        let hits = self.0.remove(&victim).unwrap_or_default();
        let mut by: HashMap<Entity, u16> = HashMap::new();
        for (attacker, damage, at) in hits {
            if attacker != killer && attacker != victim && tick.wrapping_sub(at) <= ASSIST_TICKS {
                *by.entry(attacker).or_default() += damage.min(shared::weapon::MAX_HEALTH);
            }
        }
        let mut out: Vec<Entity> = by.into_iter().filter(|(_, d)| *d >= ASSIST_DAMAGE).map(|(e, _)| e).collect();
        out.sort();
        out
    }
}

/// Running totals of each player's healing and repairing, paid out in chunks.
#[derive(Resource, Default)]
pub struct Support(HashMap<Entity, (u16, u16)>);

/// Health given to others per heal award, and hull repaired per repair award.
pub const HEAL_CHUNK: u16 = 25;
pub const REPAIR_CHUNK: u16 = 100;

impl Support {
    /// `by` healed a teammate by `hp`: whether that completes a chunk worth an award.
    pub fn healed(&mut self, by: Entity, hp: u16) -> bool {
        let tally = &mut self.0.entry(by).or_default().0;
        *tally += hp;
        let paid = *tally >= HEAL_CHUNK;
        if paid {
            *tally -= HEAL_CHUNK;
        }
        paid
    }

    pub fn repaired(&mut self, by: Entity, hull: u16) -> bool {
        let tally = &mut self.0.entry(by).or_default().1;
        *tally += hull;
        let paid = *tally >= REPAIR_CHUNK;
        if paid {
            *tally -= REPAIR_CHUNK;
        }
        paid
    }
}

fn grant_awards(
    mut awards: ResMut<Awards>,
    mut players: Query<(&PlayerId, &mut Score)>,
    matches: Query<&shared::conquest::MatchState>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (player, reason) in awards.0.drain(..) {
        let Ok((id, mut score)) = players.get_mut(player) else {
            continue;
        };
        if !live {
            continue;
        }
        score.points = score.points.saturating_add(reason.points());
        log.push(timeline.tick(), GameEvent::Scored { peer: peer_name(id.0), reason, points: reason.points() });
        let msg = ScoreAwarded { reason };
        if let Err(e) = sender.send::<_, ReliableChannel>(&msg, &server, &NetworkTarget::Single(id.0)) {
            warn!("Failed to send ScoreAwarded: {e:?}");
        }
    }
}

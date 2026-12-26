//! The announcer: a line across the top when something happens that everyone should know (a point
//! taken or lost, who's ahead, the last push), said from your side's point of view. One at a time,
//! the most important first.

use super::style::*;
use crate::player::LocalPlayer;
use crate::sound::{PlaySfx, Sfx};
use bevy::prelude::*;
use shared::conquest::{ControlPoint, MatchState, POINT_COUNT, PointState, Team, points};

/// How long a line stays, and its fades in and out.
const SHOWN_SECS: f32 = 3.4;
const FADE_SECS: f32 = 0.35;
/// A line still waiting after this long is old news.
const STALE_SECS: f32 = 6.0;
/// Ahead by this share of the tickets before anyone's called the leader.
const LEAD: f32 = 0.075;
/// The last call before the end, at this share of the tickets.
const NEARLY: f32 = 0.07;

#[derive(Component)]
struct Line;
#[derive(Component)]
struct LineTitle;
#[derive(Component)]
struct LineSub;
#[derive(Component)]
struct LineRule;

pub fn spawn(commands: &mut Commands) {
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(150),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Line,
                Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
                UiTransform::default(),
                Visibility::Hidden,
            ))
            .with_children(|l| {
                l.spawn((LineTitle, Text::new(""), bold(30.0), TextColor(TEXT), shadow()));
                l.spawn((LineRule, Node { width: px(150), height: px(2), margin: UiRect::vertical(px(2)), ..default() }, BackgroundColor(ACCENT)));
                l.spawn((LineSub, Text::new(""), font(16.0), TextColor(TEXT), shadow()));
            });
        });
}

pub struct AnnouncePlugin;

impl Plugin for AnnouncePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, announce.run_if(in_state(crate::GameState::Playing)));
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tone {
    Good,
    Bad,
    Plain,
}

#[derive(Clone, PartialEq, Debug)]
struct Call {
    title: String,
    sub: String,
    tone: Tone,
    /// More important ones go first, and cut in on lesser ones.
    weight: u8,
    sound: Option<Sfx>,
}

/// What the calls go by: the state of the match at one moment.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    owners: [Option<Team>; POINT_COUNT],
    state: MatchState,
}

impl Seen {
    /// Whether `team` holds every point that can be taken.
    fn sweeps(&self, team: Team) -> bool {
        (0..POINT_COUNT).filter(|i| points()[*i].home.is_none()).all(|i| self.owners[i] == Some(team))
    }

    /// Who's ahead, if it's by enough to say so.
    fn leader(&self) -> Option<Team> {
        let ahead = self.state.left(Team::Cobalt) - self.state.left(Team::Ember);
        (ahead.abs() >= LEAD).then_some(if ahead > 0.0 { Team::Cobalt } else { Team::Ember })
    }
}

/// What's worth saying about getting from `was` to `now`, to someone on team `me`. `leader` is who
/// was last said to be ahead.
fn calls(was: &Seen, now: &Seen, me: Team, leader: &mut Option<Team>) -> Vec<Call> {
    let mut out = Vec::new();
    let mut say = |title: String, sub: String, tone, weight, sound| out.push(Call { title, sub, tone, weight, sound });
    let them = me.other();
    let enemy = them.name().to_uppercase();
    if !now.state.live() {
        return out; // (The end has a screen of its own.)
    }
    if !was.state.live() {
        *leader = None;
        say("TAKE THE POINTS".into(), format!("{}: a new round", map_name()), Tone::Plain, 3, Some(Sfx::Call));
        return out;
    }
    for (i, def) in points().iter().enumerate() {
        let (a, b) = (was.owners[i], now.owners[i]);
        if a == b {
            continue;
        }
        // (`capture_sounds` has a chime for these.)
        if b == Some(me) {
            if now.sweeps(me) {
                say("WE HOLD EVERY POINT".into(), "Their tickets are draining fast".into(), Tone::Good, 3, None);
            } else {
                say(format!("WE'VE TAKEN {}", def.name), String::new(), Tone::Good, 1, None);
            }
        } else if b == Some(them) {
            if now.sweeps(them) {
                say(format!("{enemy} HOLDS EVERY POINT"), "Take one back: our tickets are draining fast".into(), Tone::Bad, 3, None);
            } else {
                say(format!("{enemy} HAS TAKEN {}", def.name), String::new(), Tone::Bad, 1, None);
            }
        } else if a == Some(me) {
            say(format!("WE'VE LOST {}", def.name), String::new(), Tone::Bad, 2, None);
        } else {
            say(format!("{enemy} HAS LOST {}", def.name), String::new(), Tone::Good, 1, None);
        }
    }
    let fell = |team: Team, to: f32| was.state.left(team) > to && now.state.left(team) <= to;
    let tickets = |team: Team| now.state.tickets[team.index()];
    let push = shared::conquest::LAST_PUSH;
    if fell(me, NEARLY) {
        say("WE'RE NEARLY OUT".into(), format!("{} tickets left", tickets(me)), Tone::Bad, 4, Some(Sfx::Call));
    } else if fell(them, NEARLY) {
        say(format!("{enemy} IS NEARLY OUT"), format!("{} tickets to go: finish it", tickets(them)), Tone::Good, 4, Some(Sfx::Call));
    } else if fell(me, push) {
        say("LAST STAND".into(), format!("We're down to {} tickets", tickets(me)), Tone::Bad, 5, Some(Sfx::LastPush));
    } else if fell(them, push) {
        say("LAST PUSH".into(), format!("{} is down to {} tickets", them.name(), tickets(them)), Tone::Good, 5, Some(Sfx::LastPush));
    } else if let Some(ahead) = now.leader()
        && *leader != Some(ahead)
    {
        let first = leader.is_none();
        *leader = Some(ahead);
        let (title, tone) = if ahead == me { ("WE'RE IN THE LEAD".into(), Tone::Good) } else { (format!("{enemy} IS IN THE LEAD"), Tone::Bad) };
        let sub = if first { format!("{} tickets to {}", tickets(me), tickets(them)) } else { "The round has turned".into() };
        say(title, sub, tone, 2, Some(Sfx::Call));
    }
    out
}

fn map_name() -> String {
    let id = shared::map::selected();
    id[..1].to_uppercase() + &id[1..]
}

#[derive(Default)]
struct Announcer {
    seen: Option<(Team, Seen)>,
    leader: Option<Team>,
    /// Lines waiting to be said, and for how long they have.
    waiting: Vec<(Call, f32)>,
    /// What's up, and for how long it has been.
    now: Option<(Call, f32)>,
}

#[allow(clippy::type_complexity)]
fn announce(
    time: Res<Time>,
    state: Query<&MatchState>,
    cps: Query<(&ControlPoint, &PointState)>,
    local: Query<&Team, With<LocalPlayer>>,
    mut a: Local<Announcer>,
    mut line: Single<(&mut Visibility, &mut UiTransform), With<Line>>,
    mut title: Single<(&mut Text, &mut TextColor), (With<LineTitle>, Without<LineSub>)>,
    mut sub: Single<(&mut Text, &mut TextColor), (With<LineSub>, Without<LineTitle>)>,
    mut rule: Single<(&mut Node, &mut BackgroundColor), With<LineRule>>,
    mut sfx: MessageWriter<PlaySfx>,
) {
    let a = &mut *a;
    let (Some(state), Ok(me)) = (state.iter().next(), local.single()) else {
        return;
    };
    let mut owners = [None; POINT_COUNT];
    let mut known = 0;
    for (cp, p) in &cps {
        owners[cp.0 as usize] = p.owner;
        known += 1;
    }
    if known < POINT_COUNT {
        return; // Still arriving.
    }
    let now = Seen { owners, state: *state };
    let dt = time.delta_secs();
    match &a.seen {
        // (Changed sides: start again, without a word.)
        Some((team, was)) if team == me => {
            let new = calls(was, &now, *me, &mut a.leader);
            a.waiting.extend(new.into_iter().map(|c| (c, 0.0)));
        }
        _ => a.leader = now.leader(),
    }
    a.seen = Some((*me, now));
    if !state.live() {
        a.waiting.clear();
        a.now = None;
    }

    a.waiting.iter_mut().for_each(|(_, age)| *age += dt);
    a.waiting.retain(|(_, age)| *age < STALE_SECS);
    if let Some((_, age)) = &mut a.now {
        *age += dt;
    }
    let best = (0..a.waiting.len()).max_by_key(|i| (a.waiting[*i].0.weight, core::cmp::Reverse(*i)));
    let free = match &a.now {
        None => true,
        Some((c, age)) => *age > SHOWN_SECS || (*age > 0.8 && best.is_some_and(|b| a.waiting[b].0.weight > c.weight + 1)),
    };
    if free {
        a.now = best.map(|b| (a.waiting.remove(b).0, 0.0));
        if let Some((call, _)) = &a.now {
            if let Some(sound) = call.sound {
                sfx.write(PlaySfx::local(sound).volume(0.7));
            }
            title.0.0 = call.title.clone();
            sub.0.0 = call.sub.clone();
        }
    }
    let Some((call, age)) = &a.now else {
        line.0.set_if_neq(Visibility::Hidden);
        return;
    };
    line.0.set_if_neq(Visibility::Inherited);
    let k = (age / FADE_SECS).min((SHOWN_SECS - age) / FADE_SECS).clamp(0.0, 1.0);
    let colour = match call.tone {
        Tone::Good => ACCENT,
        Tone::Bad => WARN,
        Tone::Plain => TEXT,
    };
    // (It settles into place as it arrives.)
    line.1.scale = Vec2::splat(1.0 + 0.25 * (1.0 - (age / 0.18).min(1.0)));
    title.1.0 = colour.with_alpha(k);
    sub.1.0 = TEXT.with_alpha(0.9 * k);
    rule.0.width = px(150.0 * (age / 0.4).min(1.0));
    rule.1.0 = colour.with_alpha(0.8 * k);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(owners: &str, tickets: [u16; 2]) -> Seen {
        let mut state = MatchState::new(100);
        state.tickets = tickets;
        let owner = |c| match c {
            'c' => Some(Team::Cobalt),
            'e' => Some(Team::Ember),
            _ => None,
        };
        let mut all = owners.chars().map(owner);
        Seen { owners: core::array::from_fn(|_| all.next().unwrap()), state }
    }

    fn titles(was: &Seen, now: &Seen, me: Team) -> Vec<String> {
        calls(was, now, me, &mut now.leader()).into_iter().map(|c| c.title).collect()
    }

    #[test]
    fn points_are_called_from_your_side() {
        let (a, b) = (seen("c...e", [100; 2]), seen("c.c.e", [100; 2]));
        assert_eq!(titles(&a, &b, Team::Cobalt), ["WE'VE TAKEN C"]);
        assert_eq!(titles(&a, &b, Team::Ember), ["COBALT HAS TAKEN C"]);
        assert_eq!(titles(&b, &a, Team::Cobalt), ["WE'VE LOST C"]);
        assert_eq!(titles(&b, &a, Team::Ember), ["COBALT HAS LOST C"]);
        let (a, b) = (seen("ccc.e", [100; 2]), seen("cccce", [100; 2]));
        assert_eq!(titles(&a, &b, Team::Cobalt), ["WE HOLD EVERY POINT"]);
        assert_eq!(titles(&a, &b, Team::Ember), ["COBALT HOLDS EVERY POINT"]);
        assert!(titles(&a, &a, Team::Ember).is_empty());
    }

    #[test]
    fn the_last_push_is_called_once() {
        let at = |n| seen("c...e", [60, n]);
        assert_eq!(titles(&at(21), &at(20), Team::Cobalt), ["LAST PUSH"]);
        assert_eq!(titles(&at(21), &at(20), Team::Ember), ["LAST STAND"]);
        assert!(titles(&at(20), &at(19), Team::Cobalt).is_empty());
        assert_eq!(titles(&at(8), &at(7), Team::Cobalt), ["EMBER IS NEARLY OUT"]);
    }

    #[test]
    fn the_lead_isnt_called_for_a_ticket_or_two() {
        let mut leader = None;
        let mut say = |a: [u16; 2], b: [u16; 2]| calls(&seen("c...e", a), &seen("c...e", b), Team::Cobalt, &mut leader).into_iter().map(|c| c.title).collect::<Vec<_>>();
        assert!(say([100, 100], [98, 95]).is_empty());
        assert_eq!(say([90, 83], [90, 82]), ["WE'RE IN THE LEAD"]);
        // Level again, then ahead again: nothing new.
        assert!(say([90, 82], [80, 80]).is_empty());
        assert!(say([80, 80], [80, 70]).is_empty());
        assert_eq!(say([70, 70], [60, 70]), ["EMBER IS IN THE LEAD"]);
    }

    #[test]
    fn a_new_round_is_announced_and_the_end_isnt() {
        let live = seen("c...e", [100; 2]);
        let mut over = seen("ccc.e", [40, 1]);
        over.state.lose_tickets(Team::Ember, 1);
        assert!(titles(&seen("ccc.e", [40, 1]), &over, Team::Cobalt).is_empty());
        assert_eq!(titles(&over, &live, Team::Cobalt), ["TAKE THE POINTS"]);
    }
}

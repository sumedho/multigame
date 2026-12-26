//! Sound effects. Every sound is synthesised at startup (`synth.rs`; no asset files) and mixed by
//! our own mixer (`mixer.rs`), which works out how it sounds from where you are. Windowed clients
//! only.
//!
//! Other code asks for a sound by writing a [`PlaySfx`] message. Sounds at a position in the world
//! come from there; sounds about you (your own gun, hit markers, the UI) don't. This module also
//! watches the game state for sounds of its own: footsteps, reloading, gadgets, capturing points,
//! the end of a round, looping engines, jetpacks and rockets, and the rain and the sea.

mod mixer;
mod music;
mod synth;

use crate::player::{FpsCamera, LocalPlayer};
use avian3d::prelude as av;
use bevy::audio::{AddAudioSource, AudioSinkPlayback, GlobalVolume, Volume};
use bevy::prelude::*;
use mixer::{Desk, Ear, INAUDIBLE, Loop, Place, Play, SPEED_OF_SOUND};
use shared::classes::{Class, Gadget};
use shared::conquest::{MatchState, PointState, Team};
use shared::protocol::{Health, Weapon};
use shared::vehicle::{Seat, Seated, Vehicle};
use shared::weapon::ShotKind;
use std::collections::HashMap;
use std::sync::Arc;

pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        // Start at the saved volume; silent when taking screenshots (agents run those, and nobody
        // wants a burst of gunfire from a hidden window).
        let screenshot = app.world().get_resource::<crate::Args>().is_some_and(|a| a.screenshot.is_some());
        let volume = app.world().get_resource::<crate::settings::Settings>().map_or(0.8, |s| s.volume);
        app.insert_resource(GlobalVolume::new(Volume::Linear(if screenshot { 0.0 } else { volume })));
        app.add_message::<PlaySfx>()
            .add_audio_source::<Desk>()
            .init_resource::<Desk>()
            .init_resource::<Loops>()
            .add_systems(Startup, (synthesise, start_mixer))
            .add_systems(
                Update,
                (
                    (reload_and_gadget_sounds, capture_sounds, round_sounds, footsteps),
                    (engines, jetpack, rockets, weather, play_music),
                    play_sounds,
                    follow_volume,
                )
                    .chain(),
            );
    }
}

/// The entity Bevy plays the mixer's stream on.
#[derive(Component)]
struct Output;

fn synthesise(mut commands: Commands) {
    commands.insert_resource(Sounds(Sfx::ALL.map(synth::takes).into()));
}

fn start_mixer(desk: Res<Desk>, mut streams: ResMut<Assets<Desk>>, mut commands: Commands) {
    commands.spawn((Output, AudioPlayer(streams.add(desk.clone())), PlaybackSettings::ONCE));
}

/// The volume setting applies to everything, at once (Bevy only uses it as a sound starts).
fn follow_volume(volume: Res<GlobalVolume>, mut output: Query<&mut AudioSink, With<Output>>) {
    for mut sink in &mut output {
        if volume.is_changed() || sink.is_added() {
            sink.set_volume(volume.volume);
        }
    }
}

/// How far away other people's footsteps can be heard (m).
const FOOTSTEP_EARSHOT: f32 = 40.0;
/// Dropping less than this (m) is just stepping down.
const LANDING: f32 = 0.7;

/// Someone on foot, between frames.
struct Walk {
    at: Vec3,
    /// Metres since the last footfall, and how fast they're going (smoothed).
    gone: f32,
    speed: f32,
    left: bool,
    /// Off the ground: the highest they've been.
    air: Option<f32>,
}

/// Footsteps: one for every stride anyone on foot takes along the ground (longer and heavier the
/// faster they go), and a thud when they land. Your own are "about you", a little to each side in
/// turn; other people's come from where they are, so you can hear someone coming.
#[allow(clippy::type_complexity)]
fn footsteps(
    time: Res<Time>,
    walkers: Query<
        (Entity, &shared::protocol::Position, &Health, Has<Seated>, Has<LocalPlayer>),
        With<shared::protocol::PlayerId>,
    >,
    listener: Query<&GlobalTransform, With<FpsCamera>>,
    rubble: Query<&shared::level::Rubble>,
    mut walks: Local<HashMap<Entity, Walk>>,
    mut sfx: MessageWriter<PlaySfx>,
) {
    let ear = listener.single().ok().map(|t| t.translation());
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    walks.retain(|e, _| walkers.contains(*e));
    for (entity, pos, health, seated, mine) in &walkers {
        let w = walks.entry(entity).or_insert(Walk { at: pos.0, gone: 0.0, speed: 0.0, left: false, air: None });
        let step = pos.0 - w.at;
        w.at = pos.0;
        let along = step.with_y(0.0).length();
        // Not riding, dead, swimming, or teleported (a respawn).
        if seated || !health.is_alive() || shared::terrain::is_swimming(pos.0) || step.length() > 3.0 {
            (w.gone, w.speed, w.air) = (0.0, 0.0, None);
            continue;
        }
        w.speed += (along / time.delta_secs().max(1e-3) - w.speed) * (time.delta_secs() * 8.0).min(1.0);
        if !mine && ear.is_none_or(|ear| ear.distance(pos.0) > FOOTSTEP_EARSHOT) {
            continue;
        }
        // How it sounds from here.
        let place = |sfx: Sfx, own: f32, theirs: f32, left: bool| {
            if mine {
                PlaySfx::local(sfx).volume(own).pan(if left { -0.18 } else { 0.18 })
            } else {
                PlaySfx::at(sfx, pos.0).volume(theirs)
            }
        };
        // Moving more up or down than along: in the air, until they're on something again.
        if step.y.abs() > along.max(1e-4) || w.air.is_some() {
            let top = w.air.unwrap_or(pos.y - step.y).max(pos.y);
            w.air = Some(top);
            if !shared::movement::is_grounded(pos.0, rubble) {
                continue;
            }
            w.air = None;
            let drop = top - pos.y;
            if drop > LANDING {
                let hard = (drop / 4.0).clamp(0.45, 1.0);
                sfx.write(place(Sfx::Land, 0.7 * hard, 1.2 * hard, w.left));
                w.gone = 0.0;
                continue;
            }
        }
        w.gone += along;
        // About 1.4 m a stride at a walk, 2.4 m at a run.
        if w.gone < (0.9 + 0.23 * w.speed).clamp(1.2, 2.7) {
            continue;
        }
        w.gone = 0.0;
        w.left = !w.left;
        let effort = (0.45 + w.speed * 0.09).min(1.15);
        sfx.write(place(underfoot(pos.0), 0.35 * effort, 0.9 * effort, w.left));
    }
}

/// The sound of a footfall at `feet`: wading, on a floor (or anything else built), or on earth.
fn underfoot(feet: Vec3) -> Sfx {
    if shared::terrain::water_level(feet.x, feet.z).is_some_and(|level| level > feet.y + 0.05) {
        Sfx::FootstepWater
    } else if feet.y > shared::terrain::height_at(feet) + 0.12 {
        Sfx::FootstepHard
    } else {
        Sfx::Footstep
    }
}

/// Every sound effect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sfx {
    Rifle,
    Carbine,
    Smg,
    Marksman,
    Autocannon,
    Cannon,
    Explosion,
    Hit,
    Kill,
    Hurt,
    Reload,
    Gadget,
    /// A footfall on earth, on a floor, and through shallow water.
    Footstep,
    FootstepHard,
    FootstepWater,
    /// Landing from a jump or a drop.
    Land,
    /// A round hitting the ground or a wall, or a vehicle's armour.
    Impact,
    Clang,
    /// The fresh magazine going home.
    Reloaded,
    /// A round passing close by.
    Whizz,
    CaptureWon,
    CaptureLost,
    RoundWon,
    RoundLost,
    Click,
    HoverEngine,
    TankEngine,
    GunshipEngine,
    Jetpack,
    /// A wall or bridge coming down.
    Crumble,
    /// Picked up ammo or health.
    Pickup,
    /// The gunship's autocannon overheating.
    Overheat,
    /// A rocket leaving the launcher.
    Rocket,
    /// A teammate pinged something.
    Ping,
    /// The Wasp's gun.
    Pulse,
    /// The Wasp's engine: a high, whiny loop.
    BikeEngine,
    LockTone,
    LockWarning,
    Flares,
    /// The grenade launcher: a hollow thump.
    GrenadeLauncher,
    /// The tank's machine gun.
    MachineGun,
    /// Lightning a good way off (and a volcano further off).
    Thunder,
    /// Loops: rain all round you, and the sea on a shore.
    Rain,
    Surf,
    /// The announcer has something to say, and the last push of a round.
    Call,
    LastPush,
    /// The music's layers (loops that keep time with each other: see `music.rs`).
    MusicPad,
    MusicPulse,
    MusicDrums,
    MusicBrass,
}

impl Sfx {
    const ALL: [Sfx; 50] = [
        Sfx::Rifle,
        Sfx::Carbine,
        Sfx::Smg,
        Sfx::Marksman,
        Sfx::Autocannon,
        Sfx::Cannon,
        Sfx::Explosion,
        Sfx::Hit,
        Sfx::Kill,
        Sfx::Hurt,
        Sfx::Reload,
        Sfx::Gadget,
        Sfx::Footstep,
        Sfx::FootstepHard,
        Sfx::FootstepWater,
        Sfx::Land,
        Sfx::Impact,
        Sfx::Clang,
        Sfx::Reloaded,
        Sfx::Whizz,
        Sfx::CaptureWon,
        Sfx::CaptureLost,
        Sfx::RoundWon,
        Sfx::RoundLost,
        Sfx::Click,
        Sfx::HoverEngine,
        Sfx::TankEngine,
        Sfx::GunshipEngine,
        Sfx::Jetpack,
        Sfx::Crumble,
        Sfx::Pickup,
        Sfx::Overheat,
        Sfx::Rocket,
        Sfx::Ping,
        Sfx::Pulse,
        Sfx::BikeEngine,
        Sfx::LockTone,
        Sfx::LockWarning,
        Sfx::Flares,
        Sfx::GrenadeLauncher,
        Sfx::MachineGun,
        Sfx::Thunder,
        Sfx::Rain,
        Sfx::Surf,
        Sfx::Call,
        Sfx::LastPush,
        Sfx::MusicPad,
        Sfx::MusicPulse,
        Sfx::MusicDrums,
        Sfx::MusicBrass,
    ];

    const MUSIC: [Sfx; 4] = [Sfx::MusicPad, Sfx::MusicPulse, Sfx::MusicDrums, Sfx::MusicBrass];

    pub fn shot(kind: ShotKind) -> Sfx {
        match kind {
            ShotKind::Rifle => Sfx::Rifle,
            ShotKind::Carbine => Sfx::Carbine,
            ShotKind::Smg => Sfx::Smg,
            ShotKind::Marksman => Sfx::Marksman,
            ShotKind::Autocannon => Sfx::Autocannon,
            ShotKind::Shell => Sfx::Cannon,
            ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile => Sfx::Rocket,
            ShotKind::Pulse => Sfx::Pulse,
            ShotKind::Grenade => Sfx::GrenadeLauncher,
            ShotKind::Coax | ShotKind::Mounted => Sfx::MachineGun,
        }
    }

    /// How far off (m) it's half as loud as right beside you: loud things carry.
    fn reach(self) -> f32 {
        match self {
            Sfx::Thunder => 260.0,
            Sfx::Surf => 12.0,
            Sfx::Explosion => 45.0,
            Sfx::Cannon => 40.0,
            Sfx::Marksman | Sfx::Crumble => 26.0,
            Sfx::Autocannon | Sfx::Rocket => 24.0,
            Sfx::GrenadeLauncher | Sfx::MachineGun => 18.0,
            Sfx::Rifle | Sfx::Carbine | Sfx::Pulse | Sfx::Flares => 16.0,
            Sfx::Smg => 14.0,
            Sfx::GunshipEngine => 22.0,
            Sfx::TankEngine | Sfx::BikeEngine => 14.0,
            Sfx::HoverEngine | Sfx::Clang => 11.0,
            Sfx::Footstep | Sfx::FootstepHard | Sfx::FootstepWater => 5.0,
            Sfx::Whizz => 5.0,
            _ => 8.0,
        }
    }

    /// How much of it comes back off the surroundings (0: it's in your head, not the world).
    fn echo(self) -> f32 {
        match self {
            Sfx::Explosion | Sfx::Cannon | Sfx::Marksman => 0.4,
            Sfx::Rifle | Sfx::Carbine | Sfx::Smg | Sfx::Autocannon | Sfx::MachineGun | Sfx::Pulse | Sfx::GrenadeLauncher | Sfx::Rocket | Sfx::Crumble => 0.2,
            Sfx::Impact | Sfx::Clang | Sfx::Flares | Sfx::Thunder => 0.3,
            // (A little, so that they make room for everything else: see `Voice::mix`.)
            Sfx::Rain | Sfx::Surf | Sfx::MusicPad | Sfx::MusicPulse | Sfx::MusicDrums | Sfx::MusicBrass => 0.05,
            Sfx::Footstep | Sfx::FootstepHard | Sfx::FootstepWater | Sfx::Land | Sfx::Reload | Sfx::Reloaded | Sfx::Whizz => 0.15,
            Sfx::HoverEngine | Sfx::TankEngine | Sfx::GunshipEngine | Sfx::BikeEngine | Sfx::Jetpack => 0.15,
            _ => 0.0,
        }
    }

    /// How hard it pushes everything else down for a moment (0..1).
    fn punch(self) -> f32 {
        match self {
            Sfx::Explosion | Sfx::Cannon => 1.0,
            Sfx::Marksman => 0.5,
            _ => 0.0,
        }
    }

    /// Whether it should be a little different every time (not the interface's sounds).
    fn natural(self) -> bool {
        self.echo() > 0.0
    }
}

/// Play a sound. `at: None` means "about you" (not spatial).
#[derive(Message, Clone, Copy, Debug)]
pub struct PlaySfx {
    pub sfx: Sfx,
    pub at: Option<Vec3>,
    pub volume: f32,
    /// Playback speed, which also shifts the pitch.
    pub speed: f32,
    /// For sounds about you: which side (-1 left .. 1 right).
    pub pan: f32,
}

impl PlaySfx {
    pub fn local(sfx: Sfx) -> Self {
        Self { sfx, at: None, volume: 1.0, speed: 1.0, pan: 0.0 }
    }

    pub fn at(sfx: Sfx, pos: Vec3) -> Self {
        Self { sfx, at: Some(pos), volume: 1.0, speed: 1.0, pan: 0.0 }
    }

    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    pub fn pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }
}

/// Every sound's takes, in the order of [`Sfx::ALL`].
#[derive(Resource)]
struct Sounds(Vec<Vec<Arc<[f32]>>>);

impl Sounds {
    fn takes(&self, sfx: Sfx) -> &[Arc<[f32]>] {
        &self.0[Sfx::ALL.iter().position(|s| *s == sfx).unwrap()]
    }
}

/// The looping sounds wanted this frame, by whatever makes them: set anew every frame, and any
/// that isn't fades out.
#[derive(Resource, Default)]
struct Loops(HashMap<u64, LoopSfx>);

struct LoopSfx {
    sfx: Sfx,
    /// Where, and its velocity; `None` if it's your own.
    at: Option<(Vec3, Vec3)>,
    volume: f32,
    speed: f32,
}

/// What's between the ear and a sound: nothing (0), something it can bend over (0.5), or a wall,
/// a building or a hill (1).
fn muffled(ear: Vec3, at: Vec3, rubble: &shared::level::Rubble) -> f32 {
    // (Many sounds are right on the ground or a wall: listen for a point just off it.)
    let blocked = |to: Vec3| shared::weapon::level_hit(ear, to, rubble).is_some_and(|f| (1.0 - f) * ear.distance(to) > 0.6);
    if !blocked(at + Vec3::Y * 0.7) {
        0.0
    } else if !blocked(at + Vec3::Y * 3.0) {
        0.5
    } else {
        1.0
    }
}

/// How often what's in the way of loops, and the roof over your head, are looked at again (s).
const LOOK_AGAIN: f32 = 0.2;

/// What the mixer was last told that's worth remembering.
#[derive(Default)]
struct Heard {
    /// How far through the takes we are.
    count: u32,
    last_ear: Option<Vec3>,
    velocity: Vec3,
    look_in: f32,
    indoors: bool,
    muffled: HashMap<u64, f32>,
    /// The mixer's progress, and how long it's been stuck.
    blocks: u32,
    stuck: f32,
}

/// Tell the mixer where you are and what to play.
#[allow(clippy::too_many_arguments)]
fn play_sounds(
    time: Res<Time>,
    mut requests: MessageReader<PlaySfx>,
    mut loops: ResMut<Loops>,
    sounds: Option<Res<Sounds>>,
    desk: Res<Desk>,
    listener: Query<&GlobalTransform, With<FpsCamera>>,
    rubble: Query<&shared::level::Rubble>,
    mut heard: Local<Heard>,
) {
    let heard = &mut *heard;
    let wanted = core::mem::take(&mut loops.0);
    let Some(sounds) = sounds else {
        requests.clear();
        return;
    };
    let dt = time.delta_secs().max(1e-3);
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let mut ear = listener.single().map_or(Ear::default(), |t| Ear { at: t.translation(), forward: *t.forward(), right: *t.right(), indoors: false });
    let moved = (ear.at - heard.last_ear.unwrap_or(ear.at)) / dt;
    heard.last_ear = Some(ear.at);
    // (Smoothed, and no jumps: the camera cuts to a new spot when you respawn.)
    if moved.length() < 90.0 {
        heard.velocity = heard.velocity.lerp(moved, (dt * 6.0).min(1.0));
    }
    heard.look_in -= dt;
    let look = heard.look_in <= 0.0;
    if look {
        heard.look_in = LOOK_AGAIN;
        heard.indoors = shared::weapon::level_hit(ear.at, ear.at + Vec3::Y * 9.0, rubble).is_some();
        heard.muffled.retain(|k, _| wanted.contains_key(k));
    }
    ear.indoors = heard.indoors;

    // If nobody's listening, don't let sounds pile up.
    let blocks = desk.blocks();
    heard.stuck = if blocks == heard.blocks { heard.stuck + dt } else { 0.0 };
    heard.blocks = blocks;
    let stuck = heard.stuck > 0.3;
    if stuck {
        desk.clear_plays();
    }

    let mut plays = Vec::new();
    for req in requests.read() {
        heard.count = heard.count.wrapping_add(1);
        let place = |muffled| req.at.map(|at| Place { at, reach: req.sfx.reach(), muffled });
        let gain = place(0.0).map_or(1.0, |p| mixer::hear(&ear, &p).gain.into_iter().fold(0.0, f32::max));
        if stuck || req.volume * gain < INAUDIBLE {
            continue;
        }
        let r = |k: u32| crate::sky::hash(heard.count.wrapping_mul(31).wrapping_add(k));
        let takes = sounds.takes(req.sfx);
        let (pitch, level) = if req.sfx.natural() { (0.97 + 0.06 * r(1), 0.9 + 0.2 * r(2)) } else { (1.0, 1.0) };
        plays.push(Play {
            // In turn, so the same take never comes twice running.
            samples: takes[heard.count as usize % takes.len()].clone(),
            place: place(req.at.map_or(0.0, |at| muffled(ear.at, at, rubble))),
            pan: req.pan,
            gain: req.volume * level,
            speed: req.speed * pitch,
            echo: req.sfx.echo(),
            punch: req.sfx.punch(),
        });
    }

    let loops = wanted
        .into_iter()
        .map(|(key, l)| {
            let mut speed = l.speed;
            let place = l.at.map(|(at, velocity)| {
                // Coming at you it's higher, going away lower.
                let to_ear = (ear.at - at).normalize_or_zero();
                let closing = (velocity - heard.velocity).dot(to_ear).clamp(-80.0, 80.0);
                speed *= SPEED_OF_SOUND / (SPEED_OF_SOUND - closing);
                let was = heard.muffled.entry(key).or_insert(0.0);
                if look && l.volume > 0.0 {
                    *was = muffled(ear.at, at, rubble);
                }
                Place { at, reach: l.sfx.reach(), muffled: *was }
            });
            (key, Loop { samples: sounds.takes(l.sfx)[0].clone(), place, gain: l.volume, speed, echo: l.sfx.echo(), in_time: Sfx::MUSIC.contains(&l.sfx) })
        })
        .collect();
    desk.send(ear, plays, loops);
}

// ---------------------------------------------------------------------------------------------
// Sounds driven by game state
// ---------------------------------------------------------------------------------------------

/// The magazine coming out as you start to reload, and going in as you finish; a blip when you throw a grenade or plant a
/// charge; a chirp when you pick up ammo or health; a click when you pull the trigger with nothing
/// left; a hiss when your gunship's cannon overheats.
fn reload_and_gadget_sounds(
    local: Query<(&Weapon, &Gadget, &Health, Option<&Seated>), With<LocalPlayer>>,
    guns: Query<&shared::vehicle::VehicleWeapon>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut last: Local<Option<(bool, u8, u16, u16, bool, bool, shared::weapon::WeaponKind)>>,
    mut out: MessageWriter<PlaySfx>,
) {
    let Ok((weapon, gadget, health, seated)) = local.single() else {
        *last = None;
        return;
    };
    let overheated = seated.and_then(|s| guns.get(s.vehicle).ok()).is_some_and(|g| g.overheated);
    let now = (weapon.is_reloading(), gadget.charges, weapon.reserve, health.hp, health.is_alive(), overheated, weapon.kind);
    if let Some((was_reloading, charges, reserve, hp, was_alive, was_overheated, was_kind)) = *last {
        if now.0 && !was_reloading {
            out.write(PlaySfx::local(Sfx::Reload).volume(0.6));
        }
        // (Not if you only swapped to a loaded gun.)
        if was_reloading && !now.0 && weapon.kind == was_kind && now.4 {
            out.write(PlaySfx::local(Sfx::Reloaded).volume(0.6));
        }
        if now.1 < charges {
            out.write(PlaySfx::local(Sfx::Gadget).volume(0.7));
        }
        // (Not the refill you get on respawning; and medics heal a point at a time, so a jump in
        // health is a health pack.)
        let refilled = now.2 > reserve || now.1 > charges || now.3 >= hp + 30;
        if was_alive && now.4 && refilled {
            out.write(PlaySfx::local(Sfx::Pickup).volume(0.6));
        }
        if now.5 && !was_overheated {
            out.write(PlaySfx::local(Sfx::Overheat).volume(0.5));
        }
    }
    if seated.is_none() && health.is_alive() && weapon.is_dry() && buttons.just_pressed(MouseButton::Left) {
        out.write(PlaySfx::local(Sfx::Click));
    }
    *last = Some(now);
}

/// A chime when your team takes a point, and a lower one when you lose one.
fn capture_sounds(
    points: Query<(Entity, &PointState)>,
    local: Query<&Team, With<LocalPlayer>>,
    mut owners: Local<Vec<(Entity, Option<Team>)>>,
    mut out: MessageWriter<PlaySfx>,
) {
    let Ok(me) = local.single() else {
        return;
    };
    for (entity, state) in &points {
        match owners.iter_mut().find(|(e, _)| *e == entity) {
            Some((_, owner)) if *owner != state.owner => {
                if state.owner == Some(*me) {
                    out.write(PlaySfx::local(Sfx::CaptureWon).volume(0.5));
                } else if *owner == Some(*me) {
                    out.write(PlaySfx::local(Sfx::CaptureLost).volume(0.5));
                }
                *owner = state.owner;
            }
            Some(_) => {}
            None => owners.push((entity, state.owner)),
        }
    }
}

fn round_sounds(
    state: Query<&MatchState>,
    local: Query<&Team, With<LocalPlayer>>,
    settings: Res<crate::settings::Settings>,
    mut last: Local<Option<Option<Team>>>,
    mut out: MessageWriter<PlaySfx>,
) {
    let (Ok(state), Ok(me)) = (state.single(), local.single()) else {
        return;
    };
    if let Some(prev) = *last
        && prev.is_none()
        && let Some(winner) = state.winner
    {
        out.write(PlaySfx::local(if winner == *me { Sfx::RoundWon } else { Sfx::RoundLost }).volume(0.75 * settings.music));
    }
    *last = Some(state.winner);
}

fn engine_sound(kind: Vehicle) -> Sfx {
    match kind {
        Vehicle::Buggy => Sfx::HoverEngine,
        Vehicle::Tank => Sfx::TankEngine,
        Vehicle::Gunship => Sfx::GunshipEngine,
        Vehicle::Bike => Sfx::BikeEngine,
    }
}

/// Engines idle when someone's aboard and rev with speed; silent when empty. The one you're in is
/// played plainly (not placed in the world): you're on it, so it's centred. Placed at the
/// vehicle, the chase camera swinging round behind it would throw it from ear to ear.
fn engines(
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::LinearVelocity)>,
    seated: Query<&Seated>,
    local: Query<&Seated, With<LocalPlayer>>,
    mut loops: ResMut<Loops>,
) {
    let mine = local.single().ok().map(|s| s.vehicle);
    for (vehicle, kind, pos, velocity) in &vehicles {
        if !seated.iter().any(|s| s.vehicle == vehicle && s.seat == Seat::Driver) {
            continue;
        }
        let revs = (velocity.0.length() / 30.0).min(1.0);
        let own = mine == Some(vehicle);
        // (Your own is a bit quieter than standing next to it: it's under you all the time.)
        let volume = (0.4 + revs * 0.5) * if own { 0.55 } else { 1.0 };
        // A key of its own, so getting in fades from one to the other.
        let key = vehicle.to_bits() ^ if own { 1 << 63 } else { 0 };
        let at = (!own).then_some((pos.0, velocity.0));
        loops.0.insert(key, LoopSfx { sfx: engine_sound(*kind), at, volume, speed: 0.8 + revs * 0.6 });
    }
}

/// Your jetpack, while it's burning fuel.
fn jetpack(local: Query<(Entity, &Class, &Gadget), With<LocalPlayer>>, mut last_fuel: Local<Option<u16>>, mut burning: Local<f32>, time: Res<Time>, mut loops: ResMut<Loops>) {
    let Ok((me, Class::Recon, gadget)) = local.single() else {
        *last_fuel = None;
        return;
    };
    // (Fuel goes down tick by tick, not every frame.)
    let used = last_fuel.is_some_and(|f| gadget.fuel < f);
    *last_fuel = Some(gadget.fuel);
    *burning = if used { 0.06 } else { *burning - time.delta_secs() };
    if *burning > 0.0 {
        loops.0.insert(me.to_bits(), LoopSfx { sfx: Sfx::Jetpack, at: None, volume: 0.5, speed: 1.0 });
    }
}

/// How loud each layer of the music is at its fullest: under the fight, not over it.
const MUSIC_LEVELS: [f32; 4] = [0.44, 0.38, 0.68, 0.46];

/// The music comes in layer by layer as the round runs out (`music::levels`), over a few seconds.
fn play_music(
    time: Res<Time>,
    story: Res<crate::story::Story>,
    settings: Res<crate::settings::Settings>,
    local: Query<(), With<LocalPlayer>>,
    mut now: Local<[f32; 4]>,
    mut loops: ResMut<Loops>,
) {
    let wanted = if local.is_empty() { [0.0; 4] } else { music::levels(&story) };
    for (i, sfx) in Sfx::MUSIC.into_iter().enumerate() {
        let most = time.delta_secs() / if wanted[i] > now[i] { 3.0 } else { 1.2 };
        now[i] += (wanted[i] - now[i]).clamp(-most, most);
        let volume = now[i] * MUSIC_LEVELS[i] * settings.music;
        if volume > 0.0 {
            loops.0.insert(u64::MAX - 10 - i as u64, LoopSfx { sfx, at: None, volume, speed: music::SPEED });
        }
    }
}

/// The rain (duller under a roof), and the waves from wherever the nearest shore is.
fn weather(
    time: Res<Time>,
    camera: Query<&GlobalTransform, With<FpsCamera>>,
    local: Query<(), With<LocalPlayer>>,
    mut shore: Local<Option<Vec3>>,
    mut look_in: Local<f32>,
    mut roofed: Local<f32>,
    mut harder: Local<f32>,
    story: Res<crate::story::Story>,
    mut loops: ResMut<Loops>,
) {
    let (Ok(camera), false) = (camera.single(), local.is_empty()) else {
        return;
    };
    let (ear, dt) = (camera.translation(), time.delta_secs());
    if crate::look::look().storm {
        // (It comes down harder in a round's last push.)
        let wanted = if story.last_push { 1.5 } else { 1.0 };
        *harder += (wanted - *harder) * (dt * 0.4).min(1.0);
        let roof = shared::weapon::level_hit(ear, ear + Vec3::Y * 12.0, &shared::level::NO_RUBBLE).is_some();
        *roofed += (roof as u8 as f32 - *roofed) * (dt * 5.0).min(1.0);
        loops.0.insert(u64::MAX - 1, LoopSfx { sfx: Sfx::Rain, at: None, volume: (0.30 - 0.17 * *roofed) * *harder, speed: 1.0 - 0.3 * *roofed });
    }
    if shared::map::map().terrain.sea_level.is_none() {
        return;
    }
    *look_in -= dt;
    if *look_in <= 0.0 {
        *look_in = 0.5;
        let grid = shared::terrain::grid();
        let nearest = [3.0f32, 8.0, 14.0, 21.0, 30.0, 40.0].into_iter().find_map(|d| {
            (0..12).map(|i| ear + Quat::from_rotation_y(i as f32 * core::f32::consts::TAU / 12.0) * Vec3::X * d).find(|p| grid.water_depth(p.x, p.z) > 0.1)
        });
        // (Moved over gradually, so it doesn't jump from ear to ear.)
        *shore = nearest.map(|to| shore.map_or(to, |from| from.lerp(to, 0.5)));
    }
    if let Some(at) = *shore {
        loops.0.insert(u64::MAX - 2, LoopSfx { sfx: Sfx::Surf, at: Some((at, Vec3::ZERO)), volume: 0.7, speed: 0.75 });
    }
}

/// Rockets and missiles roar as they fly, so you can hear one coming.
#[allow(clippy::type_complexity)]
fn rockets(
    time: Res<Time>,
    flying: Query<
        (Entity, &shared::protocol::Position),
        Or<(With<shared::protocol::RocketMarker>, With<shared::lockon::MissileMarker>)>,
    >,
    mut last: Local<HashMap<Entity, (Vec3, Vec3)>>,
    mut loops: ResMut<Loops>,
) {
    let dt = time.delta_secs().max(1e-3);
    last.retain(|e, _| flying.contains(*e));
    for (rocket, pos) in &flying {
        let (was, velocity) = last.entry(rocket).or_insert((pos.0, Vec3::ZERO));
        *velocity = velocity.lerp((pos.0 - *was) / dt, (dt * 10.0).min(1.0));
        *was = pos.0;
        loops.0.insert(rocket.to_bits(), LoopSfx { sfx: Sfx::Jetpack, at: Some((pos.0, *velocity)), volume: 1.2, speed: 0.85 });
    }
}

#[cfg(test)]
mod tests {
    use super::mixer::{RATE, listen, pole};
    use super::synth::{make, normalise, takes};
    use super::*;
    use core::f32::consts::TAU;

    #[test]
    fn every_sound_is_audible_and_in_range() {
        for sfx in Sfx::ALL {
            let samples = takes(sfx)[0].to_vec();
            assert!(!samples.is_empty(), "{sfx:?} is empty");
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 2.3), "{sfx:?} is too loud or has NaNs");
            let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
            assert!(rms > 0.02, "{sfx:?} is nearly silent (rms {rms})");
        }
    }

    #[test]
    fn engine_loops_are_seamless() {
        for sfx in [Sfx::HoverEngine, Sfx::TankEngine, Sfx::GunshipEngine, Sfx::BikeEngine, Sfx::Jetpack] {
            let s = normalise(&make(sfx, 0), 1.0);
            let jump = (s[s.len() - 1] - s[0]).abs();
            let typical = s.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / s.len() as f32;
            assert!(jump < typical * 8.0 + 0.05, "{sfx:?} clicks at the loop point ({jump} vs {typical})");
        }
    }

    /// Engines play all the time, so they mustn't be shrill: their energy should sit low (a rough
    /// "centre of brightness" from how fast the signal changes).
    #[test]
    fn engines_are_not_shrill() {
        for sfx in [Sfx::HoverEngine, Sfx::TankEngine, Sfx::GunshipEngine, Sfx::BikeEngine] {
            let s = normalise(&make(sfx, 0), 1.0);
            let power = s.iter().map(|x| x * x).sum::<f32>();
            let slope = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>();
            let brightness = (slope / power).sqrt() * RATE as f32 / TAU;
            assert!(brightness < 450.0, "{sfx:?} is too bright ({brightness:.0} Hz)");
        }
    }

    /// Share of a sound's energy between two frequencies.
    fn share(s: &[f32], lo: f32, hi: f32) -> f32 {
        let (a, b) = (pole(lo), pole(hi));
        let mut f = [0.0f32; 4];
        let band: f32 = s
            .iter()
            .map(|x| {
                f[0] += (x - f[0]) * b;
                f[1] += (f[0] - f[1]) * b;
                f[2] += (f[1] - f[2]) * a;
                f[3] += (f[2] - f[3]) * a;
                (f[1] - f[3]).powi(2)
            })
            .sum();
        band / s.iter().map(|x| x * x).sum::<f32>().max(1e-9)
    }

    /// Guns and explosions should hit you in the chest, not just the ears, and on a laptop too:
    /// plenty of their energy low down, but where small speakers still work.
    #[test]
    fn guns_and_explosions_have_weight() {
        for (sfx, least) in [
            (Sfx::Rifle, 0.25),
            (Sfx::Carbine, 0.25),
            (Sfx::Smg, 0.2),
            (Sfx::MachineGun, 0.25),
            (Sfx::Marksman, 0.25),
            (Sfx::Autocannon, 0.25),
            (Sfx::GrenadeLauncher, 0.25),
            (Sfx::Cannon, 0.2),
            (Sfx::Explosion, 0.2),
        ] {
            let got = share(&make(sfx, 0), 90.0, 400.0);
            assert!(got > least, "{sfx:?}: only {:.0}% of its energy is at 90-400 Hz", got * 100.0);
        }
    }

    /// A step is a thud, not a hiss; and every one's a little different.
    #[test]
    fn footsteps_thud() {
        for sfx in [Sfx::Footstep, Sfx::FootstepHard, Sfx::Land] {
            let all = takes(sfx);
            for (i, s) in all.iter().enumerate() {
                let (low, hiss) = (share(s, 60.0, 500.0), share(s, 3_000.0, 16_000.0));
                assert!(low > 0.4 && hiss < 0.1, "{sfx:?} {i}: {low:.2} low, {hiss:.2} hiss");
                assert!(i == 0 || s[..] != all[0][..]);
            }
        }
    }

    #[test]
    fn whats_underfoot() {
        let p = shared::map::test_range();
        assert_eq!(underfoot(p), Sfx::Footstep);
        assert_eq!(underfoot(p + Vec3::Y * 3.2), Sfx::FootstepHard);
    }

    #[test]
    fn walls_are_in_the_way() {
        // The test range is open; what's under it isn't.
        let p = shared::map::test_range() + Vec3::Y * 1.6;
        assert_eq!(muffled(p, p + Vec3::X * 15.0 - Vec3::Y * 1.6, &shared::level::NO_RUBBLE), 0.0);
        assert_eq!(muffled(p, p + Vec3::X * 15.0 - Vec3::Y * 12.0, &shared::level::NO_RUBBLE), 1.0);
    }

    /// 16-bit stereo PCM WAV.
    fn wav(frames: &[[f32; 2]]) -> Vec<u8> {
        let data = frames.len() as u32 * 4;
        let mut out = Vec::with_capacity(44 + data as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 2] {
            out.extend_from_slice(&v.to_le_bytes()); // PCM, stereo
        }
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 4).to_le_bytes());
        for v in [4u16, 16] {
            out.extend_from_slice(&v.to_le_bytes()); // bytes a frame, bits a sample
        }
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for s in frames.iter().flatten() {
            out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
        }
        out
    }

    /// `cargo test -p client write_sounds -- --ignored --nocapture`: every sound as the mixer
    /// plays it, as WAVs in `target/sounds/`, to listen to: each at 3, 30 and 120 m, and a few
    /// scenes (use headphones).
    #[test]
    #[ignore]
    fn write_sounds() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/sounds");
        std::fs::create_dir_all(dir).unwrap();
        let ear = Ear::default();
        let play = |sfx: Sfx, take: usize, at: Vec3, volume: f32| {
            let t = takes(sfx);
            let place = Some(Place { at, reach: sfx.reach(), muffled: 0.0 });
            Play { samples: t[take % t.len()].clone(), place, pan: 0.0, gain: volume, speed: 1.0, echo: sfx.echo(), punch: sfx.punch() }
        };
        let save = |name: &str, s: &[[f32; 2]]| std::fs::write(format!("{dir}/{name}.wav"), wav(s)).unwrap();
        for sfx in Sfx::ALL {
            let all: Vec<_> = [3.0, 30.0, 120.0].iter().flat_map(|d| listen(ear, vec![play(sfx, 0, Vec3::NEG_Z * *d, 1.0)], HashMap::new(), 2.5)).collect();
            save(&format!("{sfx:?}"), &all);
            let s = &takes(sfx)[0];
            let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            println!("{sfx:?}: {:.2} s, rms {rms:.2}, {:.0}% under 90 Hz, {:.0}% 90-400, {:.0}% over 3k", s.len() as f32 / RATE as f32, share(s, 1.0, 90.0) * 100.0, share(s, 90.0, 400.0) * 100.0, share(s, 3_000.0, 18_000.0) * 100.0);
        }
        // Someone runs past from left to right, then a rifle burst goes round you, near then far.
        let mut run = Vec::new();
        for i in 0..14 {
            run.extend(listen(ear, vec![play(Sfx::Footstep, i, Vec3::new(i as f32 * 2.3 - 15.0, -1.6, -3.0), 0.9)], HashMap::new(), 0.38));
        }
        save("scene-footsteps-passing", &run);
        // The music, a layer more every bar; then the ends of a round.
        let began = std::time::Instant::now();
        let layers = Sfx::MUSIC.map(|s| takes(s)[0].clone());
        println!("the music took {:.0} ms to make", began.elapsed().as_secs_f32() * 1000.0);
        let desk = Desk::default();
        let mut m = bevy::audio::Decodable::decoder(&desk);
        let mut score = Vec::new();
        for n in 1..=5usize {
            let on = layers.iter().zip(MUSIC_LEVELS).take(n).enumerate().map(|(i, (samples, level))| {
                (i as u64, Loop { samples: samples.clone(), place: None, gain: level * 0.7, speed: music::SPEED, echo: Sfx::MusicPad.echo(), in_time: true })
            });
            desk.send(ear, vec![], on.collect());
            let part: Vec<[f32; 2]> = (0..(4.615 * RATE as f32) as usize).map(|_| [m.next().unwrap(), m.next().unwrap()]).collect();
            let rms = (part.iter().map(|x| x[0] * x[0]).sum::<f32>() / part.len() as f32).sqrt();
            println!("music, {} layers: {:.0} dB", n.min(4), 20.0 * rms.log10());
            score.extend(part);
        }
        save("scene-music-building", &score);
        for (name, d) in [("near", 8.0), ("far", 110.0)] {
            let mut round = Vec::new();
            for i in 0..16 {
                let a = i as f32 / 16.0 * TAU;
                round.extend(listen(ear, vec![play(Sfx::Rifle, i, Vec3::new(a.sin(), 0.0, -a.cos()) * d, 1.0)], HashMap::new(), 0.5));
            }
            save(&format!("scene-rifle-circling-{name}"), &round);
        }
    }
}

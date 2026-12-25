//! Sound effects. Every sound is synthesised at startup (no asset files): short procedural
//! waveforms, encoded as in-memory WAVs and played with Bevy's audio. Windowed clients only.
//!
//! Other code asks for a sound by writing a [`PlaySfx`] message. Sounds at a position in the world
//! are spatial (panned, and quieter with distance); sounds about you (your own gun, hit markers,
//! the UI) aren't. This module also watches the game state for a few sounds of its own: reloading,
//! gadgets, capturing points, the end of a round, and looping engine and jetpack sounds.

use crate::player::{FpsCamera, LocalPlayer};
use avian3d::prelude as av;
use bevy::audio::{AudioSinkPlayback, SpatialScale, Volume};
use bevy::prelude::*;
use core::f32::consts::TAU;
use shared::classes::{Class, Gadget};
use shared::conquest::{MatchState, PointState, Team};
use shared::protocol::{Health, Weapon};
use shared::vehicle::{Seat, Seated, Vehicle};
use shared::weapon::ShotKind;
use std::sync::Arc;

pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        // Start at the saved volume; silent when taking screenshots (agents run those, and nobody
        // wants a burst of gunfire from a hidden window).
        let screenshot = app.world().get_resource::<crate::Args>().is_some_and(|a| a.screenshot.is_some());
        let volume = app.world().get_resource::<crate::settings::Settings>().map_or(0.8, |s| s.volume);
        app.insert_resource(bevy::audio::GlobalVolume::new(Volume::Linear(if screenshot { 0.0 } else { volume })));
        app.add_message::<PlaySfx>()
            .add_systems(Startup, synthesise)
            .add_observer(add_listener)
            .add_observer(add_engine)
            .add_systems(
                Update,
                (
                    (reload_and_gadget_sounds, capture_sounds, round_sounds, own_engine, engines, jetpack, footsteps),
                    play_sounds,
                )
                    .chain(),
            );
    }
}

/// Metres walked per footfall, and how far away other people's can be heard.
const STRIDE: f32 = 2.3;
const FOOTSTEP_EARSHOT: f32 = 28.0;

/// Footsteps: one for every stride anyone on foot takes along the ground. Your own are quiet and
/// "about you"; other people's come from where they are, so you can hear someone coming.
#[allow(clippy::type_complexity)]
fn footsteps(
    walkers: Query<
        (Entity, &shared::protocol::Position, &shared::protocol::Health, Has<shared::vehicle::Seated>, Has<crate::player::LocalPlayer>),
        With<shared::protocol::PlayerId>,
    >,
    listener: Query<&GlobalTransform, With<crate::player::FpsCamera>>,
    mut walked: Local<std::collections::HashMap<Entity, (Vec3, f32)>>,
    mut sfx: MessageWriter<PlaySfx>,
) {
    let ear = listener.single().ok().map(|t| t.translation());
    walked.retain(|e, _| walkers.contains(*e));
    for (entity, pos, health, seated, mine) in &walkers {
        let (last, gone) = walked.entry(entity).or_insert((pos.0, 0.0));
        let step = pos.0 - *last;
        *last = pos.0;
        let along = step.with_y(0.0).length();
        // Not riding, dead, swimming, in the air (moving more up or down than along), or
        // teleported (a respawn).
        if seated || !health.is_alive() || shared::terrain::is_swimming(pos.0) || step.y.abs() > along || along > 3.0 {
            *gone = 0.0;
            continue;
        }
        *gone += along;
        if *gone < STRIDE {
            continue;
        }
        *gone -= STRIDE;
        // Each step a little different in pitch, so they don't sound like one sample on repeat.
        let h = (pos.x * 12.9898 + pos.z * 78.233).sin() * 43758.547;
        let speed = 0.85 + 0.3 * (h - h.floor());
        if mine {
            sfx.write(PlaySfx::local(Sfx::Footstep).volume(0.15).speed(speed));
        } else if ear.is_some_and(|ear| ear.distance(pos.0) < FOOTSTEP_EARSHOT) {
            sfx.write(PlaySfx::at(Sfx::Footstep, pos.0).volume(0.6).speed(speed));
        }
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
    /// A footfall (yours, quietly; other people's from where they are).
    Footstep,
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
}

impl Sfx {
    const ALL: [Sfx; 35] = [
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
    ];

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

    /// Distance (m) within which a spatial sound plays at full volume. Beyond it, the volume falls
    /// with the square of the distance (that's how Bevy's spatial audio works), so loud things get
    /// a bigger radius to carry across the map.
    fn range(self) -> f32 {
        match self {
            Sfx::Explosion | Sfx::Cannon => 30.0,
            Sfx::Crumble => 22.0,
            Sfx::Marksman | Sfx::Autocannon | Sfx::Rocket | Sfx::GrenadeLauncher => 18.0,
            Sfx::Rifle | Sfx::Carbine | Sfx::Smg | Sfx::MachineGun => 10.0,
            Sfx::GunshipEngine => 14.0,
            Sfx::TankEngine | Sfx::HoverEngine | Sfx::BikeEngine => 8.0,
            Sfx::Pulse => 12.0,
            Sfx::Flares => 16.0,
            _ => 6.0,
        }
    }

    /// Gunfire from other players is the most common sound; it's dropped first when too many
    /// sounds are playing.
    fn droppable(self) -> bool {
        matches!(self, Sfx::Rifle | Sfx::Carbine | Sfx::Smg | Sfx::Autocannon | Sfx::Pulse | Sfx::MachineGun)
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
}

impl PlaySfx {
    pub fn local(sfx: Sfx) -> Self {
        Self { sfx, at: None, volume: 1.0, speed: 1.0 }
    }

    pub fn at(sfx: Sfx, pos: Vec3) -> Self {
        Self { sfx, at: Some(pos), volume: 1.0, speed: 1.0 }
    }

    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }
}

#[derive(Resource)]
pub struct Sounds(Vec<Handle<AudioSource>>);

impl Sounds {
    fn get(&self, sfx: Sfx) -> Handle<AudioSource> {
        self.0[Sfx::ALL.iter().position(|s| *s == sfx).unwrap()].clone()
    }
}

/// A one-shot sound that's playing (despawns itself when done).
#[derive(Component)]
struct OneShot;

const MAX_ONE_SHOTS: usize = 32;

fn play_sounds(
    mut requests: MessageReader<PlaySfx>,
    sounds: Option<Res<Sounds>>,
    playing: Query<(), With<OneShot>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        requests.clear();
        return;
    };
    let mut count = playing.iter().count();
    for req in requests.read() {
        if count >= MAX_ONE_SHOTS && req.sfx.droppable() {
            continue;
        }
        count += 1;
        let settings = PlaybackSettings::DESPAWN.with_volume(Volume::Linear(req.volume)).with_speed(req.speed);
        let player = (OneShot, AudioPlayer(sounds.get(req.sfx)));
        match req.at {
            Some(pos) => commands.spawn((
                player,
                settings.with_spatial(true).with_spatial_scale(SpatialScale::new(1.0 / req.sfx.range())),
                Transform::from_translation(pos),
            )),
            None => commands.spawn((player, settings)),
        };
    }
}

/// The camera is the listener for spatial sounds.
fn add_listener(trigger: On<Add<FpsCamera>>, mut commands: Commands) {
    commands.entity(trigger.entity).insert(SpatialListener::new(0.3));
}

// ---------------------------------------------------------------------------------------------
// Sounds driven by game state
// ---------------------------------------------------------------------------------------------

/// Reload whine when your weapon starts reloading; a blip when you throw a grenade or plant a
/// charge; a chirp when you pick up ammo or health; a click when you pull the trigger with nothing
/// left; a hiss when your gunship's cannon overheats.
fn reload_and_gadget_sounds(
    local: Query<(&Weapon, &Gadget, &Health, Option<&Seated>), With<LocalPlayer>>,
    guns: Query<&shared::vehicle::VehicleWeapon>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut last: Local<Option<(bool, u8, u16, u16, bool, bool)>>,
    mut out: MessageWriter<PlaySfx>,
) {
    let Ok((weapon, gadget, health, seated)) = local.single() else {
        *last = None;
        return;
    };
    let overheated = seated.and_then(|s| guns.get(s.vehicle).ok()).is_some_and(|g| g.overheated);
    let now = (weapon.is_reloading(), gadget.charges, weapon.reserve, health.hp, health.is_alive(), overheated);
    if let Some((was_reloading, charges, reserve, hp, was_alive, was_overheated)) = *last {
        if now.0 && !was_reloading {
            out.write(PlaySfx::local(Sfx::Reload).volume(0.6));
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
        out.write(PlaySfx::local(if winner == *me { Sfx::RoundWon } else { Sfx::RoundLost }).volume(0.6));
    }
    *last = Some(state.winner);
}

/// The looping engine sound attached to a vehicle.
#[derive(Component)]
struct Engine;

fn engine_sound(kind: Vehicle) -> Sfx {
    match kind {
        Vehicle::Buggy => Sfx::HoverEngine,
        Vehicle::Tank => Sfx::TankEngine,
        Vehicle::Gunship => Sfx::GunshipEngine,
        Vehicle::Bike => Sfx::BikeEngine,
    }
}

/// The engine of the vehicle you're in, played plainly (not placed in the world): you're on it,
/// so it's centred. Placed at the vehicle, the chase camera swinging round behind it would throw
/// it from ear to ear. That vehicle's own (placed) engine is silent meanwhile.
#[derive(Component)]
struct OwnEngine(Entity);

fn add_engine(trigger: On<Add<Vehicle>>, kinds: Query<&Vehicle>, sounds: Option<Res<Sounds>>, mut commands: Commands) {
    let (Ok(kind), Some(sounds)) = (kinds.get(trigger.entity), sounds) else {
        return;
    };
    let sfx = engine_sound(*kind);
    commands.spawn((
        Engine,
        ChildOf(trigger.entity),
        AudioPlayer(sounds.get(sfx)),
        PlaybackSettings::LOOP
            .with_volume(Volume::SILENT)
            .with_spatial(true)
            .with_spatial_scale(SpatialScale::new(1.0 / sfx.range())),
        Transform::default(),
    ));
}

/// Start (or stop) your own vehicle's engine sound as you get in and out.
fn own_engine(
    local: Query<&Seated, With<LocalPlayer>>,
    kinds: Query<&Vehicle>,
    playing: Query<(Entity, &OwnEngine)>,
    sounds: Option<Res<Sounds>>,
    mut commands: Commands,
) {
    let mine = local.single().ok().map(|s| s.vehicle).filter(|v| kinds.contains(*v));
    for (e, own) in &playing {
        if Some(own.0) != mine {
            commands.entity(e).despawn();
        }
    }
    let (Some(vehicle), Some(sounds)) = (mine, sounds) else {
        return;
    };
    if playing.iter().any(|(_, own)| own.0 == vehicle) {
        return;
    }
    let Ok(kind) = kinds.get(vehicle) else {
        return;
    };
    commands.spawn((OwnEngine(vehicle), AudioPlayer(sounds.get(engine_sound(*kind))), PlaybackSettings::LOOP.with_volume(Volume::SILENT)));
}

/// Engines idle when someone's aboard and rev with speed; silent when empty.
fn engines(
    vehicles: Query<(Entity, &av::LinearVelocity, &Children), With<Vehicle>>,
    seated: Query<&Seated>,
    local: Query<&Seated, With<LocalPlayer>>,
    mut sinks: Query<&mut SpatialAudioSink, With<Engine>>,
    mut own: Query<(&OwnEngine, &mut AudioSink)>,
) {
    let mine = local.single().ok().map(|s| s.vehicle);
    for (vehicle, velocity, children) in &vehicles {
        let crewed = seated.iter().any(|s| s.vehicle == vehicle && s.seat == Seat::Driver);
        let speed = velocity.0.length();
        let (volume, pitch) =
            if crewed { (0.35 + (speed / 30.0).min(1.0) * 0.4, 0.8 + (speed / 30.0).min(1.0) * 0.6) } else { (0.0, 0.8) };
        for child in children.iter() {
            if let Ok(mut sink) = sinks.get_mut(child) {
                // Yours is heard through `OwnEngine` instead.
                sink.set_volume(Volume::Linear(if mine == Some(vehicle) { 0.0 } else { volume }));
                sink.set_speed(pitch);
            }
        }
        for (own, mut sink) in &mut own {
            if own.0 == vehicle {
                // A bit quieter than standing next to it: it's right under you all the time.
                sink.set_volume(Volume::Linear(volume * 0.6));
                sink.set_speed(pitch);
            }
        }
    }
}

/// Your jetpack, while it's burning fuel.
fn jetpack(
    local: Query<(&Class, &Gadget), With<LocalPlayer>>,
    sounds: Option<Res<Sounds>>,
    mut sink: Query<(Entity, &mut AudioSink), With<JetpackSound>>,
    mut last_fuel: Local<Option<u16>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let burning = match local.single() {
        Ok((Class::Recon, gadget)) => {
            let burning = last_fuel.is_some_and(|f| gadget.fuel < f);
            *last_fuel = Some(gadget.fuel);
            burning
        }
        _ => {
            *last_fuel = None;
            false
        }
    };
    match sink.single_mut() {
        Ok((_, mut s)) => s.set_volume(Volume::Linear(if burning { 0.45 } else { 0.0 })),
        Err(_) => {
            commands.spawn((
                JetpackSound,
                AudioPlayer(sounds.get(Sfx::Jetpack)),
                PlaybackSettings::LOOP.with_volume(Volume::SILENT),
            ));
        }
    }
}

#[derive(Component)]
struct JetpackSound;

// ---------------------------------------------------------------------------------------------
// Synthesis
// ---------------------------------------------------------------------------------------------

const RATE: u32 = 44_100;
/// Engine loops are this long, so the repeat isn't obvious.
const ENGINE_LOOP_SECS: f32 = 4.0;

/// An engine's character, for [`Synth::engine`].
struct EngineVoice {
    /// Tones `(frequency, level)` (multiples of 0.25 Hz).
    tones: &'static [(f32, f32)],
    /// Each tone is doubled this much sharper (Hz, a multiple of 0.25), so it beats slowly.
    detune: f32,
    /// How much band-passed noise, and the band (Hz).
    noise: f32,
    band: (f32, f32),
    /// A pulse in the noise: (rate in Hz, a multiple of 0.25; depth 0..1).
    pulse: (f32, f32),
}

fn synthesise(mut sources: ResMut<Assets<AudioSource>>, mut commands: Commands) {
    let handles = Sfx::ALL
        .iter()
        .map(|&sfx| sources.add(AudioSource { bytes: Arc::from(wav(&normalise(&make(sfx), peak(sfx)))) }))
        .collect();
    commands.insert_resource(Sounds(handles));
}

/// How loud each sound is relative to the others, before any per-play volume.
fn peak(sfx: Sfx) -> f32 {
    match sfx {
        Sfx::Explosion | Sfx::Cannon => 0.95,
        Sfx::Hit | Sfx::Click | Sfx::Footstep => 0.35,
        Sfx::Whizz => 0.5,
        Sfx::Kill => 0.45,
        Sfx::HoverEngine | Sfx::TankEngine | Sfx::GunshipEngine | Sfx::BikeEngine | Sfx::Jetpack => 0.5,
        Sfx::Pulse | Sfx::Smg => 0.5,
        Sfx::LockTone => 0.35,
        Sfx::LockWarning => 0.5,
        _ => 0.7,
    }
}

fn make(sfx: Sfx) -> Vec<f32> {
    let mut s = Synth::new(sfx as u32 + 1);
    match sfx {
        // Guns are layered like recorded gunshots (see `Synth::gun`): a crack, a thump, a burst of
        // blast and a tail with echoes, saturated, plus a quiet plasma zap so they're still
        // energy weapons.
        Sfx::Rifle => s.gun(Gun {
            secs: 0.7,
            crack: (1.0, 0.004),
            thump: (170.0, 55.0, 0.045, 1.2),
            blast: (400.0, 3200.0, 0.06, 0.9),
            tail: (900.0, 0.22, 0.35),
            zap: (1400.0, 300.0, 0.12, 0.22),
            echo: 0.22,
            drive: 2.5,
        }),
        Sfx::Carbine => s.gun(Gun {
            secs: 0.55,
            crack: (1.0, 0.0035),
            thump: (190.0, 65.0, 0.035, 1.0),
            blast: (500.0, 3800.0, 0.045, 0.9),
            tail: (1000.0, 0.17, 0.3),
            zap: (1800.0, 420.0, 0.1, 0.2),
            echo: 0.18,
            drive: 2.3,
        }),
        // A heavy, chugging machine gun: deeper than the rifle, fairly short (ten a second).
        Sfx::MachineGun => s.gun(Gun {
            secs: 0.4,
            crack: (1.0, 0.004),
            thump: (140.0, 50.0, 0.04, 1.3),
            blast: (350.0, 3000.0, 0.045, 0.9),
            tail: (800.0, 0.12, 0.25),
            zap: (0.0, 0.0, 0.0, 0.0),
            echo: 0.12,
            drive: 2.6,
        }),
        // Sixteen a second, so short: a tight, punchy snap without much tail.
        Sfx::Smg => s.gun(Gun {
            secs: 0.28,
            crack: (0.8, 0.003),
            thump: (210.0, 80.0, 0.025, 0.9),
            blast: (600.0, 3500.0, 0.03, 0.8),
            tail: (1100.0, 0.08, 0.18),
            zap: (1400.0, 480.0, 0.05, 0.15),
            echo: 0.08,
            drive: 2.0,
        }),
        // The big one: a hard crack, a deep punch, and a long rolling echo down the valley.
        Sfx::Marksman => s.gun(Gun {
            secs: 1.6,
            crack: (1.3, 0.006),
            thump: (130.0, 40.0, 0.085, 1.6),
            blast: (250.0, 2800.0, 0.11, 1.0),
            tail: (650.0, 0.5, 0.5),
            zap: (2600.0, 140.0, 0.3, 0.25),
            echo: 0.35,
            drive: 3.0,
        }),
        Sfx::Autocannon => s.gun(Gun {
            secs: 0.7,
            crack: (1.0, 0.005),
            thump: (115.0, 45.0, 0.06, 1.5),
            blast: (300.0, 2600.0, 0.07, 1.0),
            tail: (700.0, 0.25, 0.35),
            zap: (900.0, 300.0, 0.08, 0.15),
            echo: 0.2,
            drive: 3.0,
        }),
        Sfx::Cannon => s.gun(Gun {
            secs: 2.4,
            crack: (1.3, 0.008),
            thump: (85.0, 28.0, 0.15, 1.9),
            blast: (150.0, 2200.0, 0.2, 1.2),
            tail: (380.0, 0.9, 0.75),
            zap: (0.0, 0.0, 0.0, 0.0),
            echo: 0.4,
            drive: 3.5,
        }),
        Sfx::Explosion => s.explosion(2.8),
        Sfx::Hit => s.notes(&[(2400.0, 0.0, 0.05)], 0.0),
        Sfx::Kill => s.notes(&[(1250.0, 0.0, 0.09), (1870.0, 0.08, 0.16)], 0.0),
        Sfx::Hurt => s.boom(0.22, 150.0, 60.0, 900.0, 200.0, 0.0),
        Sfx::Reload => s.reload(),
        Sfx::Gadget => s.notes(&[(880.0, 0.0, 0.06), (1320.0, 0.05, 0.08)], 0.2),
        // A short, dull thud with a little grit.
        Sfx::Footstep => s.footstep(),
        // A quick falling hiss.
        Sfx::Whizz => s.zap(0.16, 5200.0, 1500.0, 0.6),
        Sfx::CaptureWon => s.notes(&[(523.0, 0.0, 0.14), (659.0, 0.12, 0.14), (784.0, 0.24, 0.3)], 0.3),
        Sfx::CaptureLost => s.notes(&[(392.0, 0.0, 0.14), (330.0, 0.12, 0.14), (262.0, 0.24, 0.3)], 0.3),
        Sfx::RoundWon => s.notes(&[(523.0, 0.0, 0.18), (659.0, 0.16, 0.18), (784.0, 0.32, 0.18), (1047.0, 0.48, 0.6)], 0.3),
        Sfx::RoundLost => s.notes(&[(392.0, 0.0, 0.2), (370.0, 0.2, 0.2), (349.0, 0.4, 0.2), (262.0, 0.6, 0.7)], 0.3),
        Sfx::Click => s.notes(&[(1000.0, 0.0, 0.025)], 0.0),
        // Engines are long, soft loops: mostly filtered noise (an airy hum, a rumble, a rotor's
        // whoosh) over a quiet, slowly beating tonal core, so they don't grate after an hour.
        // Frequencies are multiples of a quarter hertz, so the four-second loop lines up.
        // The buggy: a soft turbine hum with a breathy edge.
        Sfx::HoverEngine => s.engine(EngineVoice {
            tones: &[(55.0, 0.5), (82.5, 0.25), (110.0, 0.12)],
            detune: 0.5,
            noise: 0.5,
            band: (120.0, 520.0),
            pulse: (0.0, 0.0),
        }),
        // The tank: a deep, slow-throbbing rumble.
        Sfx::TankEngine => s.engine(EngineVoice {
            tones: &[(33.0, 0.6), (49.5, 0.35), (66.0, 0.15)],
            detune: 0.25,
            noise: 0.8,
            band: (30.0, 240.0),
            pulse: (2.25, 0.25),
        }),
        // The gunship: a rotor's rhythmic whoosh over a low drone (no whine).
        Sfx::GunshipEngine => s.engine(EngineVoice {
            tones: &[(48.0, 0.45), (72.0, 0.2)],
            detune: 0.5,
            noise: 1.0,
            band: (120.0, 650.0),
            pulse: (8.5, 0.45),
        }),
        Sfx::Jetpack => s.engine(EngineVoice { tones: &[], detune: 0.0, noise: 1.0, band: (300.0, 2500.0), pulse: (9.0, 0.4) }),
        // A low rumble with plenty of clatter.
        Sfx::Crumble => s.boom(1.5, 46.0, 24.0, 1600.0, 260.0, 2.5),
        // A quick rising pair: something good happened.
        Sfx::Pickup => s.notes(&[(660.0, 0.0, 0.07), (990.0, 0.06, 0.12)], 0.1),
        // A long falling hiss.
        Sfx::Overheat => s.zap(0.7, 3200.0, 500.0, 1.0),
        // Sixteen a second: a short, punchy pulse with a bright energy edge.
        Sfx::Pulse => s.gun(Gun {
            secs: 0.25,
            crack: (0.7, 0.003),
            thump: (190.0, 75.0, 0.025, 0.9),
            blast: (700.0, 4000.0, 0.03, 0.7),
            tail: (1200.0, 0.07, 0.15),
            zap: (2600.0, 900.0, 0.06, 0.35),
            echo: 0.06,
            drive: 2.0,
        }),
        // The Wasp: a smooth, sporty turbine: a mid hum and a rushing jet of air, kept below the
        // whine.
        Sfx::BikeEngine => s.engine(EngineVoice {
            tones: &[(92.0, 0.35), (138.0, 0.18), (184.0, 0.08)],
            detune: 0.75,
            noise: 0.6,
            band: (180.0, 700.0),
            pulse: (0.0, 0.0),
        }),
        // Two bright, quick notes.
        Sfx::Ping => s.notes(&[(1568.0, 0.0, 0.06), (2093.0, 0.07, 0.1)], 0.0),
        // The launcher's seeker: a short, clean beep (repeated faster as the lock builds).
        Sfx::LockTone => s.notes(&[(1760.0, 0.0, 0.05)], 0.2),
        // In the cockpit: a two-tone alarm (repeated faster with a missile coming).
        Sfx::LockWarning => s.notes(&[(1175.0, 0.0, 0.08), (880.0, 0.09, 0.08)], 0.6),
        // Flares: a sharp pop and a hiss.
        Sfx::Flares => s.boom(0.7, 260.0, 110.0, 4200.0, 900.0, 4.0),
        // A deep, hollow "thoomp" (little crack: it's a low-pressure launcher) with a short
        // metallic ring.
        Sfx::GrenadeLauncher => {
            let mut a = s.gun(Gun {
                secs: 0.6,
                crack: (0.3, 0.003),
                thump: (130.0, 48.0, 0.09, 1.6),
                blast: (200.0, 1200.0, 0.05, 0.5),
                tail: (500.0, 0.2, 0.25),
                zap: (0.0, 0.0, 0.0, 0.0),
                echo: 0.15,
                drive: 2.2,
            });
            mix(&mut a, &s.notes(&[(620.0, 0.0, 0.06)], 0.0), 0.12);
            a
        }
        // A heavy launch thump and a long rushing hiss.
        Sfx::Rocket => {
            let mut a = s.gun(Gun {
                secs: 0.6,
                crack: (0.6, 0.004),
                thump: (100.0, 40.0, 0.08, 1.4),
                blast: (250.0, 2000.0, 0.08, 0.8),
                tail: (600.0, 0.25, 0.3),
                zap: (0.0, 0.0, 0.0, 0.0),
                echo: 0.15,
                drive: 2.5,
            });
            mix(&mut a, &s.zap(0.9, 2200.0, 700.0, 1.0), 0.5);
            a
        }
    }
}

struct Synth {
    rng: u32,
}

/// A gunshot's layers (see [`Synth::gun`]). Times in seconds.
struct Gun {
    secs: f32,
    /// The crack: (level, decay time).
    crack: (f32, f32),
    /// The punch: a sine falling from `.0` to `.1` Hz, decaying over `.2`, at level `.3`.
    thump: (f32, f32, f32, f32),
    /// The blast: noise between `.0` and `.1` Hz, decaying over `.2`, at level `.3`.
    blast: (f32, f32, f32, f32),
    /// The tail: noise below `.0` Hz, decaying over `.1`, at level `.2`.
    tail: (f32, f32, f32),
    /// A plasma zap on top: a sweep from `.0` to `.1` Hz over `.2`, at level `.3` (0: none).
    zap: (f32, f32, f32, f32),
    /// How loud the echoes off the surroundings are.
    echo: f32,
    /// Saturation: how hard it's driven into a soft clip (more is denser and louder).
    drive: f32,
}

/// A one-pole low-pass filter's coefficient for a cutoff of `f` Hz.
fn pole(f: f32) -> f32 {
    1.0 - (-TAU * f / RATE as f32).exp()
}

/// Soft clipping: squashes peaks, thickening the sound.
fn saturate(samples: &mut [f32], drive: f32) {
    let norm = drive.tanh();
    let max = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    for s in samples {
        *s = (*s / max * drive).tanh() / norm;
    }
}

/// Add darker copies of the sound `delays` seconds later, at `levels`: the slap of a shot off the
/// hills.
fn echoes(samples: &mut Vec<f32>, delays: &[(f32, f32)]) {
    let dry = samples.clone();
    let a = pole(1200.0);
    for &(delay, level) in delays {
        let d = len(delay);
        if samples.len() < dry.len() + d {
            samples.resize(dry.len() + d, 0.0);
        }
        let (mut l1, mut l2) = (0.0, 0.0);
        for (i, x) in dry.iter().enumerate() {
            l1 += (x - l1) * a;
            l2 += (l1 - l2) * a;
            samples[i + d] += l2 * level;
        }
    }
}

impl Synth {
    fn new(seed: u32) -> Self {
        Self { rng: seed.wrapping_mul(0x9E37_79B9) | 1 }
    }

    /// White noise in [-1, 1].
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// A pitch sweeping from `hi` to `lo`, slightly square, with a click of noise at the start.
    fn zap(&mut self, secs: f32, hi: f32, lo: f32, noise: f32) -> Vec<f32> {
        let n = len(secs);
        let mut phase = 0.0;
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let k = t / secs;
                phase += hi * (lo / hi).powf(k) / RATE as f32;
                let tone = (TAU * phase).sin() + 0.3 * (TAU * phase * 3.0).sin();
                let click = self.noise() * (-t / 0.012).exp() * noise;
                (tone * 0.8 + click) * (1.0 - k).powi(2) * (t / 0.002).min(1.0)
            })
            .collect()
    }

    /// A gunshot built in layers, like a recording: a sharp, bright crack of noise (a few
    /// milliseconds), a low sine thump whose pitch drops fast (the punch you feel), a burst of
    /// band-limited noise (the blast), and a dark, longer tail; an optional plasma zap; all soft
    /// clipped for density, then echoed.
    fn gun(&mut self, g: Gun) -> Vec<f32> {
        let n = len(g.secs);
        let (crack_hp, blast_lo, blast_hi, tail_lp) = (pole(2500.0), pole(g.blast.0), pole(g.blast.1), pole(g.tail.0));
        let (mut c, mut b1, mut b2, mut b3, mut b4, mut t1, mut t2, mut phase) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                // Crack: high-passed noise, gone in a few milliseconds.
                let w = self.noise();
                c += (w - c) * crack_hp;
                let crack = (w - c) * g.crack.0 * (-t / g.crack.1).exp();
                // Thump: the pitch falls most of the way within the decay time.
                let (hi, lo, decay, level) = g.thump;
                let f = lo + (hi - lo) * (-t / (decay * 0.5)).exp();
                phase += f / RATE as f32;
                let thump = (TAU * phase).sin() * level * (-t / decay).exp() * (t / 0.001).min(1.0);
                // Blast: band-passed noise (two poles each side).
                let w = self.noise();
                b1 += (w - b1) * blast_hi;
                b2 += (b1 - b2) * blast_hi;
                b3 += (w - b3) * blast_lo;
                b4 += (b3 - b4) * blast_lo;
                let blast = (b2 - b4) * 2.5 * g.blast.3 * (-t / g.blast.2).exp();
                // Tail: dark noise that swells in over 10 ms and dies away.
                let w = self.noise();
                t1 += (w - t1) * tail_lp;
                t2 += (t1 - t2) * tail_lp;
                let tail = t2 * 4.0 * g.tail.2 * (-t / g.tail.1).exp() * (t / 0.01).min(1.0);
                crack + thump + blast + tail
            })
            .collect();
        if g.zap.3 > 0.0 {
            let zap = self.zap(g.zap.2, g.zap.0, g.zap.1, 0.0);
            let max = zap.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
            let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
            for (o, z) in out.iter_mut().zip(&zap) {
                *o += z / max * peak * g.zap.3;
            }
        }
        saturate(&mut out, g.drive);
        if g.echo > 0.0 {
            echoes(&mut out, &[(0.11, g.echo), (0.27, g.echo * 0.5), (0.45, g.echo * 0.25)]);
        }
        out
    }

    /// An explosion: a hard crack, a deep sub-bass punch sweeping down to almost nothing, a roar
    /// of noise that darkens as it fades, a long low rumble, debris pattering down through the
    /// tail, and echoes rolling back off the hills.
    fn explosion(&mut self, secs: f32) -> Vec<f32> {
        let n = len(secs);
        let (crack_hp, rumble_lp) = (pole(2000.0), pole(180.0));
        let (mut c, mut r1, mut r2, mut l1, mut l2, mut d1, mut phase) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let k = t / secs;
                let w = self.noise();
                c += (w - c) * crack_hp;
                let crack = (w - c) * 1.4 * (-t / 0.01).exp();
                // Sub: 75 Hz down to 22 Hz.
                let f = 22.0 + 53.0 * (-t / 0.12).exp();
                phase += f / RATE as f32;
                let sub = (TAU * phase).sin() * 2.0 * (-t / 0.35).exp() * (t / 0.002).min(1.0);
                // Roar: noise through a low-pass that closes from bright to dull.
                let a = pole(3000.0 * (90.0f32 / 3000.0).powf(k.sqrt()));
                let w = self.noise();
                r1 += (w - r1) * a;
                r2 += (r1 - r2) * a;
                let roar = r2 * 3.5 * (-t / 0.45).exp();
                // Rumble: very low noise, slow to fade.
                let w = self.noise();
                l1 += (w - l1) * rumble_lp;
                l2 += (l1 - l2) * rumble_lp;
                let rumble = l2 * 9.0 * (-t / 1.1).exp() * (t / 0.03).min(1.0);
                // Debris: sparse, muffled ticks, thinning out.
                let pop = if t > 0.15 && self.noise() > 1.0 - 0.0015 * (1.0 - k) { self.noise() } else { 0.0 };
                d1 += (pop - d1) * pole(2500.0);
                crack + sub + roar + rumble + d1 * 3.0
            })
            .collect();
        saturate(&mut out, 3.0);
        echoes(&mut out, &[(0.18, 0.35), (0.42, 0.2), (0.75, 0.1)]);
        out
    }

    /// A low thump with rumbling noise whose brightness falls away: hits, crumbling, flares.
    /// `crackle` adds random pops through the tail.
    fn boom(&mut self, secs: f32, sub_hi: f32, sub_lo: f32, bright: f32, dull: f32, crackle: f32) -> Vec<f32> {
        let n = len(secs);
        let (mut phase, mut lp, mut lp2) = (0.0, 0.0, 0.0);
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let k = t / secs;
                phase += sub_hi * (sub_lo / sub_hi).powf(k) / RATE as f32;
                let cutoff = bright * (dull / bright).powf(k.sqrt());
                let a = 1.0 - (-TAU * cutoff / RATE as f32).exp();
                lp += (self.noise() - lp) * a;
                lp2 += (lp - lp2) * a;
                let pop = if crackle > 0.0 && self.noise() > 1.0 - 0.004 * crackle * (1.0 - k) { self.noise() } else { 0.0 };
                let env = (t / 0.003).min(1.0) * (-k * 4.0).exp();
                ((TAU * phase).sin() * 0.9 + lp2 * 2.5 + pop * 0.6) * env
            })
            .collect()
    }

    /// A soft scuff on dirt: a muffled heel, then a lighter roll of the toe, with a little grit.
    /// No tone (a thump on every stride got tiresome fast).
    fn footstep(&mut self) -> Vec<f32> {
        let n = len(0.13);
        let (mut lp, mut lp2, mut hp, mut grit) = (0.0, 0.0, 0.0, 0.0);
        let soft = 1.0 - (-TAU * 700.0 / RATE as f32).exp();
        let sand = 1.0 - (-TAU * 3500.0 / RATE as f32).exp();
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let x = self.noise();
                lp += (x - lp) * soft;
                lp2 += (lp - lp2) * soft;
                // Grit: a band of noise round 2-3 kHz.
                hp += (x - hp) * sand;
                let band = hp - grit;
                grit += (hp - grit) * soft * 2.5;
                let burst = |at: f32, decay: f32| if t < at { 0.0 } else { ((t - at) / 0.004).min(1.0) * (-(t - at) / decay).exp() };
                let heel = burst(0.0, 0.018);
                let toe = burst(0.045, 0.025) * 0.6;
                lp2 * 3.0 * (heel + toe) + band * 0.35 * (heel * 0.5 + toe)
            })
            .collect()
    }

    /// Short tones `(frequency, start, duration)`, softly square (`buzz` adds odd harmonics).
    fn notes(&mut self, notes: &[(f32, f32, f32)], buzz: f32) -> Vec<f32> {
        let end = notes.iter().map(|(_, start, dur)| start + dur).fold(0.0, f32::max);
        let mut out = vec![0.0; len(end + 0.02)];
        for &(freq, start, dur) in notes {
            let first = len(start);
            for i in 0..len(dur) {
                let t = i as f32 / RATE as f32;
                let p = TAU * freq * t;
                let wave = p.sin() + buzz * ((3.0 * p).sin() / 3.0 + (5.0 * p).sin() / 5.0);
                let env = (t / 0.004).min(1.0) * (1.0 - t / dur).powi(2);
                out[first + i] += wave * env;
            }
        }
        out
    }

    /// A charging whine between two clicks.
    fn reload(&mut self) -> Vec<f32> {
        let secs = 0.55;
        let mut out = vec![0.0; len(secs)];
        for (i, v) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let click = |at: f32| if (at..at + 0.015).contains(&t) { (-(t - at) / 0.004).exp() } else { 0.0 };
            let f = 350.0 + 900.0 * (t / secs);
            let whine = (TAU * f * t).sin() * 0.25 * (t / secs) * (1.0 - t / secs) * 4.0;
            *v = whine + (click(0.0) + click(0.42)) * self.noise();
        }
        out
    }

    /// A seamless engine loop of [`ENGINE_LOOP_SECS`] (see [`EngineVoice`]): soft tones, each
    /// doubled a hair sharp so they beat slowly (no static drone), plus band-passed noise, an
    /// optional pulse (a rotor, a throb), a slow drift in level, and a gentle low-pass over it
    /// all. Every frequency is a multiple of a quarter hertz, so the loop lines up.
    fn engine(&mut self, v: EngineVoice) -> Vec<f32> {
        let n = len(ENGINE_LOOP_SECS);
        let lp_a = |f: f32| 1.0 - (-TAU * f / RATE as f32).exp();
        let (lo, hi) = (lp_a(v.band.0), lp_a(v.band.1));
        let soften = lp_a(1600.0);
        let (mut l1, mut l2, mut h1, mut h2, mut out_lp) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut raw: Vec<f32> = (0..n + n / 8)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                // Band-passed noise: low-passed at the top of the band, minus low-passed at the
                // bottom (two poles each, for a softer slope).
                let white = self.noise();
                h1 += (white - h1) * hi;
                h2 += (h1 - h2) * hi;
                l1 += (white - l1) * lo;
                l2 += (l1 - l2) * lo;
                let band = (h2 - l2) * 3.0;
                let tone: f32 = v
                    .tones
                    .iter()
                    .map(|(f, level)| level * 0.5 * ((TAU * f * t).sin() + (TAU * (f + v.detune) * t).sin()))
                    .sum();
                let pulse = 1.0 - v.pulse.1 * (0.5 + 0.5 * (TAU * v.pulse.0 * t).sin());
                // A slow wander in level (a quarter and three quarters of a hertz).
                let drift = 1.0 + 0.08 * (TAU * 0.25 * t).sin() + 0.05 * (TAU * 0.75 * t + 1.0).sin();
                let x = (tone + band * v.noise * pulse) * drift;
                out_lp += (x - out_lp) * soften;
                out_lp
            })
            .collect();
        // Crossfade the extra tail into the start, so the noise doesn't click at the loop point.
        let fade = n / 8;
        for i in 0..fade {
            let k = i as f32 / fade as f32;
            raw[i] = raw[i] * k + raw[n + i] * (1.0 - k);
        }
        raw.truncate(n);
        raw
    }
}

fn len(secs: f32) -> usize {
    (secs * RATE as f32) as usize
}

fn mix(into: &mut Vec<f32>, other: &[f32], level: f32) {
    if into.len() < other.len() {
        into.resize(other.len(), 0.0);
    }
    for (a, b) in into.iter_mut().zip(other) {
        *a += b * level;
    }
}

fn normalise(samples: &[f32], peak: f32) -> Vec<f32> {
    let max = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    samples.iter().map(|s| s / max * peak).collect()
}

/// 16-bit mono PCM WAV.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_and_in_range() {
        for sfx in Sfx::ALL {
            let samples = normalise(&make(sfx), peak(sfx));
            assert!(!samples.is_empty(), "{sfx:?} is empty");
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "{sfx:?} clips or has NaNs");
            let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
            assert!(rms > 0.02, "{sfx:?} is nearly silent (rms {rms})");
        }
    }

    #[test]
    fn engine_loops_are_seamless() {
        for sfx in [Sfx::HoverEngine, Sfx::TankEngine, Sfx::GunshipEngine, Sfx::BikeEngine, Sfx::Jetpack] {
            let s = normalise(&make(sfx), 1.0);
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
            let s = normalise(&make(sfx), 1.0);
            let power = s.iter().map(|x| x * x).sum::<f32>();
            let slope = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>();
            let brightness = (slope / power).sqrt() * RATE as f32 / TAU;
            assert!(brightness < 450.0, "{sfx:?} is too bright ({brightness:.0} Hz)");
        }
    }

    #[test]
    fn bevy_can_decode_every_sound() {
        use bevy::audio::{Decodable, Source};
        for sfx in Sfx::ALL {
            let samples = normalise(&make(sfx), peak(sfx));
            let source = AudioSource { bytes: Arc::from(wav(&samples)) };
            let decoder = source.decoder();
            assert_eq!(decoder.sample_rate().get(), RATE, "{sfx:?}");
            assert_eq!(decoder.count(), samples.len(), "{sfx:?} decoded to the wrong length");
        }
    }

    /// Share of a sound's energy below 200 Hz (its weight).
    fn low_share(s: &[f32]) -> f32 {
        let a = pole(200.0);
        let (mut l1, mut l2) = (0.0f32, 0.0f32);
        let low: f32 = s
            .iter()
            .map(|x| {
                l1 += (x - l1) * a;
                l2 += (l1 - l2) * a;
                l2 * l2
            })
            .sum();
        low / s.iter().map(|x| x * x).sum::<f32>().max(1e-9)
    }

    /// Guns and explosions should hit you in the chest, not just the ears: a real share of their
    /// energy down low.
    #[test]
    fn guns_and_explosions_have_weight() {
        for (sfx, least) in [
            (Sfx::Rifle, 0.2),
            (Sfx::Carbine, 0.15),
            (Sfx::Marksman, 0.2),
            (Sfx::Autocannon, 0.2),
            (Sfx::GrenadeLauncher, 0.3),
            (Sfx::Cannon, 0.3),
            (Sfx::Explosion, 0.4),
        ] {
            let share = low_share(&make(sfx));
            assert!(share > least, "{sfx:?}: only {:.0}% of its energy is below 200 Hz", share * 100.0);
        }
    }

    /// `cargo test -p client write_sounds -- --ignored`: every sound as a WAV in
    /// `target/sounds/`, to listen to.
    #[test]
    #[ignore]
    fn write_sounds() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/sounds");
        std::fs::create_dir_all(dir).unwrap();
        for sfx in Sfx::ALL {
            let samples = normalise(&make(sfx), peak(sfx));
            std::fs::write(format!("{dir}/{sfx:?}.wav"), wav(&samples)).unwrap();
            println!("{sfx:?}: {:.0}% below 200 Hz", low_share(&samples) * 100.0);
        }
    }

    #[test]
    fn wav_header_is_valid() {
        let w = wav(&[0.0, 0.5, -0.5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
    }
}

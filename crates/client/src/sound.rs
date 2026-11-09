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
                    (reload_and_gadget_sounds, capture_sounds, round_sounds, own_engine, engines, jetpack),
                    play_sounds,
                )
                    .chain(),
            );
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
}

impl Sfx {
    const ALL: [Sfx; 32] = [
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
    ];

    pub fn shot(kind: ShotKind) -> Sfx {
        match kind {
            ShotKind::Rifle => Sfx::Rifle,
            ShotKind::Carbine => Sfx::Carbine,
            ShotKind::Smg => Sfx::Smg,
            ShotKind::Marksman => Sfx::Marksman,
            ShotKind::Autocannon => Sfx::Autocannon,
            ShotKind::Shell => Sfx::Cannon,
            ShotKind::Rocket | ShotKind::Missile => Sfx::Rocket,
            ShotKind::Pulse => Sfx::Pulse,
            ShotKind::Grenade => Sfx::GrenadeLauncher,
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
            Sfx::Rifle | Sfx::Carbine | Sfx::Smg => 10.0,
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
        matches!(self, Sfx::Rifle | Sfx::Carbine | Sfx::Smg | Sfx::Autocannon | Sfx::Pulse)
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

const RATE: u32 = 22_050;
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
        Sfx::Hit | Sfx::Click => 0.35,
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
        // Plasma guns: a falling zap with a burst of noise at the start.
        Sfx::Rifle => s.zap(0.16, 1500.0, 260.0, 0.5),
        Sfx::Carbine => s.zap(0.12, 1900.0, 420.0, 0.4),
        // Sixteen a second, so short and not shrill: a quick, low, papery snap.
        Sfx::Smg => s.zap(0.055, 1400.0, 480.0, 0.6),
        Sfx::Marksman => {
            let mut a = s.zap(0.45, 2600.0, 140.0, 0.8);
            mix(&mut a, &s.boom(0.5, 110.0, 50.0, 1800.0, 300.0, 0.0), 0.6);
            a
        }
        Sfx::Autocannon => {
            let mut a = s.boom(0.22, 140.0, 60.0, 2500.0, 500.0, 0.0);
            mix(&mut a, &s.zap(0.08, 900.0, 300.0, 0.3), 0.4);
            a
        }
        Sfx::Cannon => s.boom(1.1, 70.0, 32.0, 3500.0, 180.0, 0.3),
        Sfx::Explosion => s.boom(1.7, 55.0, 28.0, 3000.0, 140.0, 1.0),
        Sfx::Hit => s.notes(&[(2400.0, 0.0, 0.05)], 0.0),
        Sfx::Kill => s.notes(&[(1250.0, 0.0, 0.09), (1870.0, 0.08, 0.16)], 0.0),
        Sfx::Hurt => s.boom(0.22, 150.0, 60.0, 900.0, 200.0, 0.0),
        Sfx::Reload => s.reload(),
        Sfx::Gadget => s.notes(&[(880.0, 0.0, 0.06), (1320.0, 0.05, 0.08)], 0.2),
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
        // A short, sharp crack (it fires sixteen a second).
        Sfx::Pulse => s.zap(0.07, 2600.0, 900.0, 0.35),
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
        // A deep, hollow "thoomp" with a short metallic ring.
        Sfx::GrenadeLauncher => {
            let mut a = s.boom(0.32, 150.0, 55.0, 700.0, 180.0, 0.0);
            mix(&mut a, &s.notes(&[(620.0, 0.0, 0.05)], 0.0), 0.25);
            a
        }
        // A thump and a long rushing hiss.
        Sfx::Rocket => {
            let mut a = s.boom(0.25, 90.0, 50.0, 1500.0, 300.0, 0.0);
            mix(&mut a, &s.zap(0.9, 2200.0, 700.0, 1.0), 0.7);
            a
        }
    }
}

struct Synth {
    rng: u32,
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

    /// A low thump with rumbling noise whose brightness falls away: shots, hits and explosions.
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

    #[test]
    fn wav_header_is_valid() {
        let w = wav(&[0.0, 0.5, -0.5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
    }
}

//! The sounds themselves, synthesised at startup (no asset files): each is a short waveform built
//! from filtered noise and sines. How they're placed, echoed and mixed is `mixer.rs`'s business.

use core::f32::consts::TAU;
use std::sync::Arc;

use super::{Sfx, music};
use super::mixer::{RATE, pole};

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

/// Every take of a sound, ready to play. No two takes are quite alike, so a burst of fire or a run
/// of footsteps isn't one recording over and over.
pub fn takes(sfx: Sfx) -> Vec<Arc<[f32]>> {
    (0..take_count(sfx)).map(|take| normalise(&make(sfx, take), peak(sfx)).into()).collect()
}

pub fn take_count(sfx: Sfx) -> u32 {
    match sfx {
        Sfx::Footstep | Sfx::FootstepHard | Sfx::FootstepWater => 6,
        Sfx::Rifle | Sfx::Carbine | Sfx::Smg | Sfx::MachineGun | Sfx::Autocannon | Sfx::Pulse | Sfx::Impact => 4,
        Sfx::Explosion | Sfx::Marksman | Sfx::Cannon | Sfx::Land | Sfx::Clang | Sfx::Whizz | Sfx::Thunder => 3,
        Sfx::Crumble | Sfx::GrenadeLauncher | Sfx::Rocket => 2,
        _ => 1,
    }
}

/// How loud each sound is relative to the others, before any per-play volume.
fn peak(sfx: Sfx) -> f32 {
    match sfx {
        // (Over 1 is fine: the mixer's limiter catches it.)
        Sfx::Explosion => 2.2,
        Sfx::Thunder => 2.0,
        Sfx::Rain | Sfx::Surf => 0.5,
        Sfx::Cannon => 1.9,
        Sfx::Marksman => 1.3,
        Sfx::Rifle | Sfx::Carbine | Sfx::MachineGun | Sfx::Autocannon | Sfx::GrenadeLauncher | Sfx::Rocket | Sfx::Crumble => 0.85,
        Sfx::Hit | Sfx::Click => 0.35,
        Sfx::Impact | Sfx::Clang => 0.6,
        Sfx::Whizz => 0.5,
        Sfx::Kill => 0.45,
        Sfx::HoverEngine | Sfx::TankEngine | Sfx::GunshipEngine | Sfx::BikeEngine | Sfx::Jetpack => 0.5,
        Sfx::Pulse | Sfx::Smg => 0.65,
        Sfx::LockTone => 0.35,
        Sfx::MusicPad | Sfx::MusicPulse | Sfx::MusicBrass => 0.5,
        Sfx::MusicDrums => 0.8,
        Sfx::Call => 0.5,
        Sfx::RoundWon | Sfx::RoundLost | Sfx::LastPush => 0.9,
        Sfx::LockWarning => 0.5,
        _ => 0.7,
    }
}

pub fn make(sfx: Sfx, take: u32) -> Vec<f32> {
    let mut s = Synth::new(sfx as u32 + 1 + take * 101);
    // Each take of a gun is a hair higher or lower.
    s.pitch = 1.0 + 0.06 * (take as f32 / take_count(sfx) as f32 - 0.4);
    match sfx {
        // Guns are layered like recorded gunshots (see `Synth::gun`): a crack, a thump, a burst of
        // blast and a tail, saturated, plus a quiet plasma zap so they're still
        // energy weapons.
        Sfx::Rifle => s.gun(Gun {
            secs: 0.7,
            crack: (1.0, 0.004),
            thump: (190.0, 62.0, 0.065, 1.5),
            blast: (400.0, 3200.0, 0.06, 0.9),
            tail: (900.0, 0.22, 0.35),
            zap: (1400.0, 300.0, 0.12, 0.14),
            drive: 2.5,
        }),
        Sfx::Carbine => s.gun(Gun {
            secs: 0.55,
            crack: (1.0, 0.0035),
            thump: (210.0, 74.0, 0.05, 1.3),
            blast: (500.0, 3800.0, 0.045, 0.9),
            tail: (1000.0, 0.17, 0.3),
            zap: (1800.0, 420.0, 0.1, 0.13),
            drive: 2.3,
        }),
        // A heavy, chugging machine gun: deeper than the rifle, fairly short (ten a second).
        Sfx::MachineGun => s.gun(Gun {
            secs: 0.4,
            crack: (1.0, 0.004),
            thump: (165.0, 58.0, 0.055, 1.6),
            blast: (350.0, 3000.0, 0.045, 0.9),
            tail: (800.0, 0.12, 0.25),
            zap: (0.0, 0.0, 0.0, 0.0),
            drive: 2.6,
        }),
        // Sixteen a second, so short: a tight, punchy snap without much tail.
        Sfx::Smg => s.gun(Gun {
            secs: 0.28,
            crack: (0.8, 0.003),
            thump: (230.0, 88.0, 0.035, 1.2),
            blast: (600.0, 3500.0, 0.03, 0.8),
            tail: (1100.0, 0.08, 0.18),
            zap: (1400.0, 480.0, 0.05, 0.15),
            drive: 2.0,
        }),
        // The big one: a hard crack, a deep punch, and a long rolling echo down the valley.
        Sfx::Marksman => s.gun(Gun {
            secs: 1.6,
            crack: (1.3, 0.006),
            thump: (160.0, 48.0, 0.12, 1.9),
            blast: (250.0, 2800.0, 0.11, 1.0),
            tail: (650.0, 0.5, 0.5),
            zap: (2600.0, 140.0, 0.3, 0.25),
            drive: 3.0,
        }),
        Sfx::Autocannon => s.gun(Gun {
            secs: 0.7,
            crack: (1.0, 0.005),
            thump: (140.0, 52.0, 0.08, 1.8),
            blast: (300.0, 2600.0, 0.07, 1.0),
            tail: (700.0, 0.25, 0.35),
            zap: (900.0, 300.0, 0.08, 0.15),
            drive: 3.0,
        }),
        Sfx::Cannon => s.gun(Gun {
            secs: 2.4,
            crack: (1.3, 0.008),
            thump: (130.0, 36.0, 0.24, 2.2),
            blast: (150.0, 2200.0, 0.2, 1.2),
            tail: (380.0, 0.9, 0.75),
            zap: (0.0, 0.0, 0.0, 0.0),
            drive: 3.5,
        }),
        Sfx::Explosion => s.explosion(2.8),
        Sfx::Thunder => s.thunder(),
        // A steady hush with drops pattering nearby.
        Sfx::Rain => {
            let mut a = s.engine(EngineVoice { tones: &[], detune: 0.0, noise: 0.5, band: (500.0, 6000.0), pulse: (0.0, 0.0) });
            for _ in 0..260 {
                let at = 0.5 * (s.noise() + 1.0) * (ENGINE_LOOP_SECS - 0.05);
                let f = 900.0 + 1400.0 * (s.noise() + 1.0);
                let level = 0.10 + 0.10 * s.noise().abs();
                let drop: Vec<f32> = (0..len(0.012)).map(|i| i as f32 / RATE as f32).map(|t| (TAU * f * t).sin() * (-t / 0.003).exp()).collect();
                mix_at(&mut a, &drop, at, level);
            }
            a
        }
        // One long wash of a wave to each loop.
        Sfx::Surf => s.engine(EngineVoice { tones: &[], detune: 0.0, noise: 0.6, band: (120.0, 1500.0), pulse: (0.25, 0.85) }),
        Sfx::Hit => s.notes(&[(2400.0, 0.0, 0.05)], 0.0),
        Sfx::Kill => s.notes(&[(1250.0, 0.0, 0.09), (1870.0, 0.08, 0.16)], 0.0),
        Sfx::Hurt => s.boom(0.22, 150.0, 60.0, 900.0, 200.0, 0.0),
        Sfx::Reload => s.reload(),
        Sfx::Gadget => s.notes(&[(880.0, 0.0, 0.06), (1320.0, 0.05, 0.08)], 0.2),
        Sfx::Footstep => s.footstep(Ground::Earth),
        Sfx::FootstepHard => s.footstep(Ground::Floor),
        Sfx::FootstepWater => s.splash(),
        Sfx::Land => s.land(),
        Sfx::Impact => s.impact(),
        Sfx::Clang => s.metal(0.4, 410.0, 0.07),
        // The magazine home (a solid clunk), then the bolt: back, and forward harder.
        Sfx::Reloaded => {
            let mut a = s.metal(0.3, 320.0, 0.02);
            let (back, forward) = (s.metal(0.1, 900.0, 0.012), s.metal(0.16, 620.0, 0.025));
            mix_at(&mut a, &back, 0.13, 0.45);
            mix_at(&mut a, &forward, 0.21, 0.8);
            a
        }
        // A quick falling hiss.
        Sfx::Whizz => s.zap(0.16, 5200.0, 1500.0, 0.6),
        Sfx::CaptureWon => s.notes(&[(523.0, 0.0, 0.14), (659.0, 0.12, 0.14), (784.0, 0.24, 0.3)], 0.3),
        Sfx::CaptureLost => s.notes(&[(392.0, 0.0, 0.14), (330.0, 0.12, 0.14), (262.0, 0.24, 0.3)], 0.3),
        Sfx::RoundWon => music::victory(&mut s),
        Sfx::RoundLost => music::defeat(&mut s),
        Sfx::LastPush => music::horn(&mut s),
        // A low, soft pair: listen.
        Sfx::Call => s.notes(&[(392.0, 0.0, 0.16), (587.0, 0.11, 0.34)], 0.15),
        Sfx::MusicPad => music::pad(),
        Sfx::MusicPulse => music::pulse(),
        Sfx::MusicDrums => music::drums(&mut s),
        Sfx::MusicBrass => music::brass(),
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
            thump: (215.0, 84.0, 0.035, 1.2),
            blast: (700.0, 4000.0, 0.03, 0.7),
            tail: (1200.0, 0.07, 0.15),
            zap: (2600.0, 900.0, 0.06, 0.35),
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
                    drive: 2.5,
            });
            mix(&mut a, &s.zap(0.9, 2200.0, 700.0, 1.0), 0.5);
            a
        }
    }
}

pub struct Synth {
    rng: u32,
    pitch: f32,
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
    /// Saturation: how hard it's driven into a soft clip (more is denser and louder).
    drive: f32,
}

/// Noise between two frequencies (two poles each side).
struct Band {
    lo: f32,
    hi: f32,
    s: [f32; 4],
}

impl Band {
    fn new(lo: f32, hi: f32) -> Self {
        Self { lo: pole(lo), hi: pole(hi), s: [0.0; 4] }
    }

    fn pass(&mut self, x: f32) -> f32 {
        let s = &mut self.s;
        s[0] += (x - s[0]) * self.hi;
        s[1] += (s[0] - s[1]) * self.hi;
        s[2] += (s[1] - s[2]) * self.lo;
        s[3] += (s[2] - s[3]) * self.lo;
        s[1] - s[3]
    }
}

/// What's underfoot.
#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Earth,
    Floor,
}

/// Soft clipping: squashes peaks, thickening the sound.
fn saturate(samples: &mut [f32], drive: f32) {
    let norm = drive.tanh();
    let max = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    for s in samples {
        *s = (*s / max * drive).tanh() / norm;
    }
}

/// Put the weight of a sound at its front: after the hit (`secs`) the rest drops to `tail` of
/// what it was. Saturating brings a tail up with everything else, and then shots run together
/// into a roar.
fn front(samples: &mut [f32], secs: f32, tail: f32) {
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        *s *= tail + (1.0 - tail) * (-(t / secs).powi(2)).exp();
    }
}

impl Synth {
    pub fn new(seed: u32) -> Self {
        Self { rng: seed.wrapping_mul(0x9E37_79B9) | 1, pitch: 1.0 }
    }

    /// White noise in [-1, 1].
    pub fn noise(&mut self) -> f32 {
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
    /// clipped for density. (The mixer adds the echo.)
    fn gun(&mut self, g: Gun) -> Vec<f32> {
        let n = len(g.secs);
        let mut body = Band::new(90.0, 420.0);
        let (crack_hp, blast_lo, blast_hi, tail_lp) = (pole(2500.0), pole(g.blast.0), pole(g.blast.1), pole(g.tail.0));
        let (mut c, mut b1, mut b2, mut b3, mut b4, mut t1, mut t2, mut phase) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                // Crack: high-passed noise, gone in a few milliseconds.
                let w = self.noise();
                c += (w - c) * crack_hp;
                let crack = (w - c) * 1.7 * g.crack.0 * (-t / g.crack.1).exp();
                // Thump: the pitch falls most of the way within the decay time.
                let (hi, lo, decay, level) = g.thump;
                let f = (lo + (hi - lo) * (-t / (decay * 0.7)).exp()) * self.pitch;
                phase += f / RATE as f32;
                // (Driven, for overtones: they carry the punch on speakers that can't play the note.)
                let thump = ((TAU * phase).sin() * 2.2).tanh() * level * (-t / decay).exp() * (t / 0.001).min(1.0);
                // Body: a thick shove of low noise with it.
                let w = self.noise();
                let body = body.pass(w) * level * 1.6 * (-t / (decay * 1.3)).exp() * (t / 0.002).min(1.0);
                // Blast: band-passed noise (two poles each side).
                let w = self.noise();
                b1 += (w - b1) * blast_hi;
                b2 += (b1 - b2) * blast_hi;
                b3 += (w - b3) * blast_lo;
                b4 += (b3 - b4) * blast_lo;
                let blast = (b2 - b4) * 3.2 * g.blast.3 * (-t / g.blast.2).exp();
                // Tail: dark noise that swells in over 10 ms and dies away.
                let w = self.noise();
                t1 += (w - t1) * tail_lp;
                t2 += (t1 - t2) * tail_lp;
                let tail = t2 * 4.0 * g.tail.2 * (-t / g.tail.1).exp() * (t / 0.01).min(1.0);
                crack + thump + body + blast + tail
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
        front(&mut out, g.thump.2 * 1.1, 0.16);
        out
    }

    /// An explosion: a hard crack, a deep sub-bass punch sweeping down to almost nothing, a roar
    /// of noise that darkens as it fades, a long low rumble, and debris pattering down through
    /// the tail.
    fn explosion(&mut self, secs: f32) -> Vec<f32> {
        let n = len(secs);
        let mut body = Band::new(60.0, 330.0);
        let (crack_hp, rumble_lp) = (pole(2000.0), pole(180.0));
        let (mut c, mut r1, mut r2, mut l1, mut l2, mut d1, mut phase) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let k = t / secs;
                let w = self.noise();
                c += (w - c) * crack_hp;
                let crack = (w - c) * 1.4 * (-t / 0.01).exp();
                // Punch: 150 Hz down to 34 Hz, driven hard for overtones, so it's still a punch on
                // speakers that can't play anything that low.
                let f = (34.0 + 116.0 * (-t / 0.09).exp()) * self.pitch;
                phase += f / RATE as f32;
                let sub = ((TAU * phase).sin() * 2.5).tanh() * 1.9 * (-t / 0.38).exp() * (t / 0.002).min(1.0);
                // And a shove of low noise, that a sine alone lacks.
                let w = self.noise();
                let shove = body.pass(w) * 4.0 * (-t / 0.22).exp() * (t / 0.004).min(1.0);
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
                crack + sub + shove + roar + rumble + d1 * 3.0
            })
            .collect();
        saturate(&mut out, 3.0);
        front(&mut out, 0.3, 0.22);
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

    /// A footfall: a boot's weight coming down (a dull thud with no note to it: a tuned thump on
    /// every stride got tiresome fast), then the sole rolling off it. What it's on makes the
    /// difference: earth is all thud with a crunch of grit, a floor is a knock.
    fn footstep(&mut self, on: Ground) -> Vec<f32> {
        let vary = |s: &mut Self, by: f32| 1.0 + by * s.noise();
        let (weight, heavy) = (vary(self, 0.12), if on == Ground::Floor { 0.022 } else { 0.034 });
        let mut thud = Band::new(65.0 * weight, 260.0 * weight);
        let (mut heel, mut sole, mut grit) = match on {
            Ground::Earth => (Band::new(180.0, 700.0), Band::new(200.0, 1_000.0), Band::new(900.0, 2_600.0)),
            Ground::Floor => (Band::new(300.0, 1_100.0), Band::new(350.0, 1_400.0), Band::new(1_500.0, 4_000.0)),
        };
        let (knock, crunch) = if on == Ground::Floor { (1.5, 0.07) } else { (0.7, 0.3) };
        let roll = 0.075 * vary(self, 0.2);
        let mut grain = 0.0;
        (0..len(0.24))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let hit = |at: f32, rise: f32, fall: f32| if t < at { 0.0 } else { ((t - at) / rise).min(1.0) * (-(t - at) / fall).exp() };
                // Grit comes in separate little crunches, not a hiss.
                if self.noise() > 0.985 {
                    grain = 1.0;
                }
                grain *= 0.992;
                let w = [self.noise(), self.noise(), self.noise(), self.noise()];
                thud.pass(w[0]) * 5.0 * hit(0.0, 0.003, heavy)
                    + heel.pass(w[1]) * knock * hit(0.0, 0.0015, 0.014)
                    + thud.pass(w[0]) * 1.2 * hit(roll, 0.008, 0.03)
                    + sole.pass(w[2]) * knock * 0.35 * hit(roll, 0.01, 0.028)
                    + grit.pass(w[3]) * crunch * grain * (hit(0.004, 0.004, 0.03) + 0.7 * hit(roll, 0.012, 0.04))
            })
            .collect()
    }

    /// A stride through shallow water: a slosh and a few drops.
    fn splash(&mut self) -> Vec<f32> {
        let (mut body, mut spray) = (Band::new(150.0, 700.0), Band::new(700.0, 3_000.0));
        let mut out: Vec<f32> = (0..len(0.38))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let (a, b) = (self.noise(), self.noise());
                body.pass(a) * 2.0 * (t / 0.012).min(1.0) * (-t / 0.06).exp() + spray.pass(b) * (t / 0.03).min(1.0) * (-t / 0.085).exp()
            })
            .collect();
        // Drops: quick little upward chirps.
        for _ in 0..4 {
            let (at, f) = (len(0.05 + 0.2 * self.noise().abs()), 500.0 + 500.0 * self.noise().abs());
            for i in 0..len(0.03) {
                let t = i as f32 / RATE as f32;
                out[at + i] += (TAU * (f + f * 8.0 * t) * t).sin() * 0.07 * (t / 0.003).min(1.0) * (1.0 - t / 0.03);
            }
        }
        out
    }

    /// Landing from a drop: both boots at once, and a rattle of kit.
    fn land(&mut self) -> Vec<f32> {
        let (mut thud, mut slap, mut kit) = (Band::new(50.0, 230.0), Band::new(250.0, 1_100.0), Band::new(1_600.0, 4_200.0));
        (0..len(0.35))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let (a, b, c) = (self.noise(), self.noise(), self.noise());
                let rattle = [0.05f32, 0.085, 0.13].iter().map(|at| if t < *at { 0.0 } else { (-(t - at) / 0.008).exp() }).sum::<f32>();
                thud.pass(a) * 6.0 * (t / 0.003).min(1.0) * (-t / 0.06).exp()
                    + slap.pass(b) * 1.1 * (t / 0.002).min(1.0) * (-t / 0.022).exp()
                    + kit.pass(c) * 0.22 * rattle
            })
            .collect()
    }

    /// A round hitting earth or a wall: a hard smack and bits falling.
    fn impact(&mut self) -> Vec<f32> {
        let (mut smack, mut thud, mut bits) = (Band::new(500.0, 3_200.0), Band::new(90.0, 380.0), Band::new(1_200.0, 4_000.0));
        let mut grain = 0.0;
        (0..len(0.3))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                if self.noise() > 0.997 {
                    grain = 1.0;
                }
                grain *= 0.98;
                let (a, b, c) = (self.noise(), self.noise(), self.noise());
                smack.pass(a) * 1.6 * (-t / 0.012).exp() + thud.pass(b) * 3.0 * (-t / 0.028).exp() + bits.pass(c) * 0.5 * grain * (-t / 0.09).exp()
            })
            .collect()
    }

    /// Struck metal: partials that don't belong to any one note, dying at their own rates.
    fn metal(&mut self, secs: f32, pitch: f32, ring: f32) -> Vec<f32> {
        let mut knock = Band::new(120.0, 900.0);
        let pitch = pitch * (1.0 + 0.1 * self.noise());
        (0..len(secs))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let tone: f32 = [(1.0f32, 1.0f32), (2.32, 0.7), (4.25, 0.45), (6.63, 0.3)]
                    .iter()
                    .map(|(f, level)| level * (TAU * pitch * f * t).sin() * (-t * f.sqrt() / ring).exp())
                    .sum();
                tone * 0.35 + knock.pass(self.noise()) * 2.6 * (-t / 0.02).exp()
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

    /// The catch, and the empty magazine sliding out.
    fn reload(&mut self) -> Vec<f32> {
        let mut out = self.metal(0.4, 760.0, 0.015);
        let mut slide = Band::new(700.0, 2_400.0);
        for (i, v) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let rub = if (0.06..0.2).contains(&t) { ((t - 0.06) / 0.14 * core::f32::consts::PI).sin() } else { 0.0 };
            *v += slide.pass(self.noise()) * 0.5 * rub;
        }
        let drop = self.metal(0.15, 480.0, 0.015);
        mix_at(&mut out, &drop, 0.2, 0.6);
        out
    }

    /// Thunder from a way off: no crack, but one heavy roll after another, each duller, tumbling
    /// away over several seconds.
    fn thunder(&mut self) -> Vec<f32> {
        let mut out = vec![0.0; len(6.5)];
        let mut at = 0.0;
        for i in 0..9 {
            let (k, uneven) = (i as f32 / 9.0, self.noise().abs());
            let (mut body, mut low) = (Band::new(45.0, 420.0 - 260.0 * k), 0.0f32);
            let (attack, fall) = (0.012 + 0.10 * k, 0.28 + 0.75 * k);
            let a = pole(110.0);
            let roll: Vec<f32> = (0..len((fall * 4.0).min(3.0)))
                .map(|i| {
                    let t = i as f32 / RATE as f32;
                    let w = self.noise();
                    low += (w - low) * a;
                    (body.pass(w) * 2.4 + low * 5.0) * (t / attack).min(1.0) * (-t / fall).exp()
                })
                .collect();
            mix_at(&mut out, &roll, at, (1.0 - 0.75 * k) * (0.55 + 0.45 * uneven));
            at += 0.10 + 0.55 * k + 0.35 * uneven;
        }
        saturate(&mut out, 1.8);
        // (Down to nothing by the end.)
        let n = out.len();
        for (i, s) in out.iter_mut().enumerate() {
            *s *= ((n - i) as f32 / len(1.5) as f32).min(1.0);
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
    mix_at(into, other, 0.0, level);
}

/// Add `other` to it, starting `secs` in.
fn mix_at(into: &mut Vec<f32>, other: &[f32], secs: f32, level: f32) {
    let from = len(secs);
    if into.len() < from + other.len() {
        into.resize(from + other.len(), 0.0);
    }
    for (a, b) in into[from..].iter_mut().zip(other) {
        *a += b * level;
    }
}

pub fn normalise(samples: &[f32], peak: f32) -> Vec<f32> {
    let max = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    samples.iter().map(|s| s / max * peak).collect()
}

//! The mixer: everything you hear is mixed here, into one stereo stream that Bevy plays.
//!
//! Bevy's own spatial audio only turns a sound down with distance (and not at all within its
//! range) and never makes one ear less than half as loud as the other. Here, with distance, a
//! sound gets quieter from the first metre, loses its top end (air, hills), arrives later (sound
//! takes a third of a second to cover 100 m) and sinks into the echo off the surroundings, which
//! is what makes far things sound far. Direction is a difference in level, timing and brightness
//! between the ears, and what's behind you is a little duller. Things behind walls are muffled.
//!
//! The loudest thing going on sets the scale (`top`): well below it, sounds make room, so in a
//! firefight you hear your own gun and the near ones, not a wall of all of them, and when it's
//! quiet you hear footsteps. The big bangs push everything else down for a moment besides
//! (`duck`), and a limiter at the end keeps a pile of explosions from clipping, so they can be
//! loud.
//!
//! [`Mixer::render`] is plain arithmetic, so the tests listen to it.

use bevy::audio::{ChannelCount, Decodable, SampleRate, Source};
use bevy::prelude::*;
use core::f32::consts::TAU;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RATE: u32 = 44_100;
/// Frames mixed at a time: positions and levels are worked out once each, and glided between.
const BLOCK: usize = 256;
/// Sounds playing at once (besides loops); past it the quietest gives way.
const MAX_VOICES: usize = 48;
/// Anything quieter than this isn't worth playing.
pub const INAUDIBLE: f32 = 0.003;
/// Metres a second.
pub const SPEED_OF_SOUND: f32 = 343.0;
/// How much later a sound right to one side reaches the other ear (s).
const EAR_GAP: f32 = 0.00066;
/// Turned down by this before the limiter, so that only the big bangs reach it: a firefight
/// squashed flat against it all the time has no punch left.
const HEADROOM: f32 = 0.42;
/// The loudest sample that leaves the limiter.
const CEILING: f32 = 0.92;

/// A one-pole low-pass filter's coefficient for a cutoff of `f` Hz.
pub fn pole(f: f32) -> f32 {
    1.0 - (-TAU * f / RATE as f32).exp()
}

/// Where a sound is.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: Vec3,
    /// How far off it's half as loud as right beside you (m).
    pub reach: f32,
    /// What's in the way: 0 (nothing) to 1 (a solid wall or hill).
    pub muffled: f32,
}

/// Whoever's listening.
#[derive(Clone, Copy, Debug)]
pub struct Ear {
    pub at: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    /// Under a roof: a short, bright echo rather than a long, dull one.
    pub indoors: bool,
}

impl Default for Ear {
    fn default() -> Self {
        Self { at: Vec3::ZERO, forward: Vec3::NEG_Z, right: Vec3::X, indoors: false }
    }
}

/// A sound to play once.
#[derive(Clone)]
pub struct Play {
    pub samples: Arc<[f32]>,
    /// `None`: about you (not placed in the world), at `pan` (-1 left .. 1 right).
    pub place: Option<Place>,
    pub pan: f32,
    pub gain: f32,
    pub speed: f32,
    /// How much of it echoes.
    pub echo: f32,
    /// How hard it pushes other sounds down (0..1).
    pub punch: f32,
}

/// A looping sound, as it should be now.
#[derive(Clone)]
pub struct Loop {
    pub samples: Arc<[f32]>,
    pub place: Option<Place>,
    pub gain: f32,
    pub speed: f32,
    pub echo: f32,
    /// Keeps time with every other loop that does (of the same length and speed), whenever each
    /// starts: the layers of the music.
    pub in_time: bool,
}

/// What the game wants to hear, picked up by the mixer before each block.
#[derive(Default)]
struct Inbox {
    plays: Vec<Play>,
    /// Every loop that should be playing (by a key of the game's choosing); others fade out.
    loops: HashMap<u64, Loop>,
    ear: Ear,
}

/// The game's end of the mixer; as an asset, the stream for Bevy to play.
#[derive(Asset, TypePath, Resource, Clone, Default)]
pub struct Desk {
    inbox: Arc<Mutex<Inbox>>,
    /// Counts up as blocks are mixed, so the game can tell whether anyone's listening.
    blocks: Arc<AtomicU32>,
}

impl Desk {
    pub fn blocks(&self) -> u32 {
        self.blocks.load(Ordering::Relaxed)
    }

    pub fn send(&self, ear: Ear, plays: Vec<Play>, loops: HashMap<u64, Loop>) {
        let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        inbox.ear = ear;
        inbox.plays.extend(plays);
        inbox.loops = loops;
    }

    /// Forget sounds nobody has listened to (no audio device, or a browser that won't start the
    /// audio until you click), or they'd all go off at once later.
    pub fn clear_plays(&self) {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner()).plays.clear();
    }
}

impl Decodable for Desk {
    type Decoder = Mixer;

    fn decoder(&self) -> Mixer {
        Mixer::new(self.clone())
    }
}

/// How a sound reaches each ear (left, right).
#[derive(Clone, Copy, Debug)]
pub struct Heard {
    pub gain: [f32; 2],
    /// Low-pass cutoffs (Hz).
    cutoff: [f32; 2],
    /// How much later than the nearer ear (frames).
    late: [f32; 2],
    /// How much goes to the echo.
    echo: f32,
    /// How long it takes to get here (s).
    delay: f32,
}

/// A sound about you.
fn at_you(pan: f32) -> Heard {
    Heard { gain: [(1.0 - pan).sqrt(), (1.0 + pan).sqrt()], cutoff: [20_000.0; 2], late: [0.0; 2], echo: 1.0, delay: 0.0 }
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// How loud something `d` metres off is, from 1 right beside you.
fn loudness(d: f32, reach: f32) -> f32 {
    1.0 / (1.0 + (d / reach).powf(1.35))
}

/// How a sound at `place` sounds to `ear`.
pub fn hear(ear: &Ear, place: &Place) -> Heard {
    let to = place.at - ear.at;
    let d = to.length();
    let dir = to / d.max(1e-3);
    // Very close, it's all round you rather than to one side.
    let near = (d / 1.5).min(1.0);
    let side = dir.dot(ear.right).clamp(-1.0, 1.0) * near;
    let behind = (-dir.dot(ear.forward)).max(0.0) * near;
    let level = loudness(d, place.reach) * (1.0 - 0.2 * behind) * (1.0 - 0.45 * place.muffled);
    // Air (and all that's in it) eats the high notes: 10 kHz at 25 m, 3 at 100, 1.5 at 200.
    let bright = 19_000.0 / (1.0 + (d / 28.0).powf(1.25)) * (1.0 - 0.45 * behind) * (1.0 - 0.85 * place.muffled);
    // Your head's in the way of the far ear.
    let shade = |away: f32| (bright * (1.0 - 0.65 * away.max(0.0))).max(250.0);
    let late = EAR_GAP * RATE as f32;
    Heard {
        gain: [level * (1.0 - 0.86 * side).sqrt(), level * (1.0 + 0.86 * side).sqrt()],
        cutoff: [shade(side), shade(-side)],
        late: [late * side.max(0.0), late * (-side).max(0.0)],
        // The echo fades far slower than the sound itself, so distant things are mostly echo.
        echo: level.powf(0.6),
        delay: d / SPEED_OF_SOUND,
    }
}

struct Voice {
    samples: Arc<[f32]>,
    /// Its key, if it's a loop.
    key: Option<u64>,
    place: Option<Place>,
    pan: f32,
    /// Where in the samples it's got to.
    pos: f64,
    /// Frames before it gets here.
    wait: usize,
    speed: f32,
    gain: f32,
    echo: f32,
    punch: f32,
    /// Its samples' peak: how loud it is in itself.
    peak: f32,
    /// As last heard, and each ear's two-pole low-pass.
    now: Option<([f32; 2], [f32; 2], f32)>,
    filter: [[f32; 2]; 2],
    /// A loop nobody wants any more, fading out.
    ending: bool,
}

impl Voice {
    /// How loud it is to `ear`, roughly.
    fn level(&self, ear: &Ear) -> f32 {
        let h = self.place.map_or_else(|| at_you(self.pan), |p| hear(ear, &p));
        self.gain * h.gain[0].max(h.gain[1])
    }

    /// Mix the next block into `dry` and `wet`, `duck`ed, with `top` the loudest thing going on.
    /// False once it's finished.
    fn mix(&mut self, ear: &Ear, duck: f32, top: f32, dry: &mut [[f32; 2]; BLOCK], wet: &mut [[f32; 2]; BLOCK]) -> bool {
        let from = self.wait.min(BLOCK);
        self.wait -= from;
        if from == BLOCK {
            return true;
        }
        let heard = self.place.map_or_else(|| at_you(self.pan), |p| hear(ear, &p));
        // Making room for what's louder. (Not the interface: it doesn't echo.)
        let loud = self.gain * self.peak * heard.gain[0].max(heard.gain[1]);
        let room = if self.echo > 0.0 { (loud / (top * 0.6).max(1e-4)).min(1.0).powf(0.65) } else { 1.0 };
        let gain = if self.ending { 0.0 } else { self.gain * room * (1.0 - 0.6 * duck * (1.0 - self.punch)) };
        let target = (heard.gain.map(|g| g * gain), heard.late, heard.echo * self.echo * gain);
        // Glide to where it is now over the block (loops start from silence).
        let was = self.now.unwrap_or(if self.key.is_some() { ([0.0; 2], target.1, 0.0) } else { target });
        let a = heard.cutoff.map(pole);
        let (n, len) = (self.samples.len(), self.samples.len() as f64);
        let per = 1.0 / (BLOCK - from) as f32;
        // Both ears hear about as much of the echo, whatever side it's on.
        let level = heard.gain[0].hypot(heard.gain[1]).max(1e-6);
        let lean = heard.gain.map(|g| 0.5 + 0.5 * g / level);
        for i in from..BLOCK {
            let k = (i - from) as f32 * per;
            for e in 0..2 {
                let late = was.1[e] + (target.1[e] - was.1[e]) * k;
                let mut p = self.pos - (late * self.speed) as f64;
                if self.key.is_some() {
                    p = p.rem_euclid(len);
                }
                let x = if p < 0.0 || p >= len {
                    0.0
                } else {
                    let (j, f) = (p as usize, p.fract() as f32);
                    let next = if j + 1 < n { self.samples[j + 1] } else if self.key.is_some() { self.samples[0] } else { 0.0 };
                    self.samples[j] + (next - self.samples[j]) * f
                };
                let lp = &mut self.filter[e];
                lp[0] += (x - lp[0]) * a[e];
                lp[1] += (lp[0] - lp[1]) * a[e];
                dry[i][e] += lp[1] * (was.0[e] + (target.0[e] - was.0[e]) * k);
                wet[i][e] += lp[1] * (was.2 + (target.2 - was.2) * k) * lean[e];
            }
            self.pos += self.speed as f64;
            if self.key.is_some() && self.pos >= len {
                self.pos -= len;
            }
        }
        self.now = Some(target);
        !self.ending && (self.key.is_some() || self.pos < len + 64.0)
    }
}

/// The echo off the surroundings: four delay lines feeding each other (a feedback delay network),
/// losing their top end each time round, and a couple of distinct slaps off the hills.
struct Echo {
    lines: [Vec<f32>; 4],
    dull: [f32; 4],
    slap: Vec<f32>,
    slap_lp: f32,
    at: usize,
    /// 0 out of doors .. 1 inside.
    room: f32,
}

/// The lines' lengths (frames; primes, so their echoes don't pile up), and the slaps'.
const LINES: [usize; 4] = [1_907, 2_683, 3_511, 4_409];
const SLAPS: [usize; 2] = [5_501, 9_203];

impl Echo {
    fn new() -> Self {
        Self { lines: LINES.map(|n| vec![0.0; n]), dull: [0.0; 4], slap: vec![0.0; SLAPS[1] + 1], slap_lp: 0.0, at: 0, room: 0.0 }
    }

    fn mix(&mut self, indoors: bool, input: &[[f32; 2]; BLOCK], out: &mut [[f32; 2]; BLOCK]) {
        self.room += (if indoors { 1.0 } else { 0.0 } - self.room) * 0.03;
        let room = self.room;
        // How long it takes to die away (s), how dull each trip leaves it, and how loud it is.
        let (secs, dull, level) = (1.7 - 1.1 * room, pole(1_600.0 + 2_600.0 * room), 0.42 + 0.2 * room);
        let keep = LINES.map(|n| 10f32.powf(-3.0 * n as f32 / (secs * RATE as f32)));
        let slap_dull = pole(1_300.0);
        for (x, out) in input.iter().zip(out) {
            let mut o = [0.0; 4];
            for i in 0..4 {
                self.dull[i] += (self.lines[i][self.at % LINES[i]] - self.dull[i]) * dull;
                o[i] = self.dull[i] * keep[i];
            }
            let shared = (o[0] + o[1] + o[2] + o[3]) * 0.5;
            for i in 0..4 {
                self.lines[i][self.at % LINES[i]] = x[i % 2] + o[i] - shared;
            }
            let n = self.slap.len();
            self.slap_lp += ((x[0] + x[1]) * 0.5 - self.slap_lp) * slap_dull;
            self.slap[self.at % n] = self.slap_lp;
            let slap = |back: usize| self.slap[(self.at + n - back) % n] * (1.0 - room);
            out[0] += (o[0] + o[2]) * level + slap(SLAPS[0]) * 0.45 + slap(SLAPS[1]) * 0.12;
            out[1] += (o[1] + o[3]) * level + slap(SLAPS[0]) * 0.12 + slap(SLAPS[1]) * 0.35;
            self.at += 1;
        }
    }
}

/// Turns loud moments down just before they'd clip (it looks 3 ms ahead).
struct Limiter {
    ahead: [[f32; 2]; Limiter::AHEAD],
    at: usize,
    /// The recent peak, and the gain in use.
    peak: f32,
    gain: f32,
}

impl Limiter {
    const AHEAD: usize = 132;

    fn new() -> Self {
        Self { ahead: [[0.0; 2]; Self::AHEAD], at: 0, peak: 0.0, gain: 1.0 }
    }

    fn pass(&mut self, x: [f32; 2]) -> [f32; 2] {
        let out = core::mem::replace(&mut self.ahead[self.at], x);
        self.at = (self.at + 1) % Self::AHEAD;
        // Lets go over about a sixth of a second.
        self.peak = x[0].abs().max(x[1].abs()).max(self.peak * 0.99986);
        let want = (CEILING / self.peak.max(1e-6)).min(1.0);
        self.gain += (want - self.gain) * if want < self.gain { 0.035 } else { 0.0008 };
        // What little gets past is rounded off, not cut.
        out.map(|v| {
            let v = v * self.gain;
            if v.abs() > 0.85 { v.signum() * (0.85 + 0.14 * ((v.abs() - 0.85) / 0.14).tanh()) } else { v }
        })
    }
}

/// The listening end: an endless stereo stream.
pub struct Mixer {
    desk: Desk,
    ear: Ear,
    /// How many have been mixed.
    frames: u64,
    voices: Vec<Voice>,
    /// How far everything else is pushed down by a big bang (0..1).
    duck: f32,
    /// How loud the loudest thing lately was.
    top: f32,
    echo: Echo,
    limiter: Limiter,
    out: [f32; BLOCK * 2],
    next: usize,
}

impl Mixer {
    pub fn new(desk: Desk) -> Self {
        Self {
            desk,
            ear: Ear::default(),
            frames: 0,
            voices: Vec::with_capacity(MAX_VOICES + 16),
            duck: 0.0,
            top: 0.0,
            echo: Echo::new(),
            limiter: Limiter::new(),
            out: [0.0; BLOCK * 2],
            next: BLOCK * 2,
        }
    }

    fn start(&mut self, p: Play) {
        if p.samples.is_empty() {
            return;
        }
        let delay = p.place.map_or(0.0, |place| hear(&self.ear, &place).delay);
        let voice = Voice {
            peak: peak(&p.samples),
            samples: p.samples,
            key: None,
            place: p.place,
            pan: p.pan,
            pos: 0.0,
            wait: (delay * RATE as f32) as usize,
            speed: p.speed,
            gain: p.gain,
            echo: p.echo,
            punch: p.punch,
            now: None,
            filter: [[0.0; 2]; 2],
            ending: false,
        };
        let level = voice.level(&self.ear);
        if level < INAUDIBLE {
            return;
        }
        let playing = self.voices.iter().filter(|v| v.key.is_none()).count();
        if playing >= MAX_VOICES {
            // (What's nearly over counts for less.)
            let worth = |v: &Voice| v.level(&self.ear) * (1.0 - v.pos as f32 / v.samples.len() as f32).max(0.0);
            let quietest = self.voices.iter().enumerate().filter(|(_, v)| v.key.is_none()).map(|(i, v)| (i, worth(v))).min_by(|a, b| a.1.total_cmp(&b.1));
            match quietest {
                Some((i, l)) if l < level => self.voices.swap_remove(i),
                _ => return,
            };
        }
        self.voices.push(voice);
    }

    fn read_inbox(&mut self) {
        // (Never wait for the game: if it's writing just now, look again next block.)
        let desk = self.desk.clone();
        let Ok(mut inbox) = desk.inbox.try_lock() else {
            return;
        };
        self.ear = inbox.ear;
        for p in core::mem::take(&mut inbox.plays) {
            self.start(p);
        }
        for v in &mut self.voices {
            if let Some(key) = v.key {
                match inbox.loops.get(&key) {
                    Some(l) => {
                        (v.place, v.gain, v.echo, v.ending) = (l.place, l.gain, l.echo, false);
                        v.speed += (l.speed - v.speed) * 0.2;
                    }
                    None => v.ending = true,
                }
            }
        }
        for (key, l) in &inbox.loops {
            if l.gain > 0.0 && !l.samples.is_empty() && !self.voices.iter().any(|v| v.key == Some(*key)) {
                self.voices.push(Voice {
                    peak: peak(&l.samples),
                    samples: l.samples.clone(),
                    key: Some(*key),
                    place: l.place,
                    pan: 0.0,
                    pos: if l.in_time { (self.frames as f64 * l.speed as f64) % l.samples.len() as f64 } else { (key.wrapping_mul(7_919) % l.samples.len() as u64) as f64 },
                    wait: 0,
                    speed: l.speed,
                    gain: l.gain,
                    echo: l.echo,
                    punch: 0.0,
                    now: None,
                    filter: [[0.0; 2]; 2],
                    ending: false,
                });
            }
        }
    }

    /// Mix the next [`BLOCK`] frames into `out`.
    fn render(&mut self) {
        self.read_inbox();
        self.duck *= 0.982; // (half gone in a fifth of a second)
        for v in self.voices.iter().filter(|v| v.punch > 0.0 && v.wait < BLOCK && v.pos == 0.0) {
            self.duck = self.duck.max((v.punch * v.level(&self.ear) * 1.5).min(1.0));
        }
        self.top *= 0.984; // (half in a quarter of a second)
        for v in self.voices.iter().filter(|v| v.key.is_none() && v.wait < BLOCK && v.pos == 0.0) {
            self.top = self.top.max(v.level(&self.ear) * v.peak);
        }
        let (mut dry, mut wet) = ([[0.0; 2]; BLOCK], [[0.0; 2]; BLOCK]);
        let (ear, duck, top) = (self.ear, self.duck, self.top);
        self.voices.retain_mut(|v| v.mix(&ear, duck, top, &mut dry, &mut wet));
        self.echo.mix(ear.indoors, &wet, &mut dry);
        for (i, x) in dry.into_iter().enumerate() {
            let [l, r] = self.limiter.pass(x.map(|v| v * HEADROOM));
            (self.out[i * 2], self.out[i * 2 + 1]) = (l, r);
        }
        self.next = 0;
        self.frames += BLOCK as u64;
        self.desk.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

impl Iterator for Mixer {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.next >= self.out.len() {
            self.render();
        }
        self.next += 1;
        Some(self.out[self.next - 1])
    }
}

impl Source for Mixer {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        const { ChannelCount::new(2).unwrap() }
    }

    fn sample_rate(&self) -> SampleRate {
        const { SampleRate::new(RATE).unwrap() }
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Listening to the mixer, for tests: play `plays` and get `secs` of (left, right).
#[cfg(test)]
pub fn listen(ear: Ear, plays: Vec<Play>, loops: HashMap<u64, Loop>, secs: f32) -> Vec<[f32; 2]> {
    let desk = Desk::default();
    desk.send(ear, plays, loops);
    let mut m = desk.decoder();
    (0..(secs * RATE as f32) as usize).map(|_| [m.next().unwrap(), m.next().unwrap()]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A burst of white noise: every frequency at once.
    fn burst(secs: f32) -> Arc<[f32]> {
        let mut x = 0x1234_5678u32;
        (0..(secs * RATE as f32) as usize)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32 - 0.5) * 0.8
            })
            .collect()
    }

    fn play(at: Vec3, echo: f32) -> Play {
        Play { samples: burst(0.2), place: Some(Place { at, reach: 20.0, muffled: 0.0 }), pan: 0.0, gain: 0.6, speed: 1.0, echo, punch: 0.0 }
    }

    fn at(at: Vec3, echo: f32) -> Vec<[f32; 2]> {
        listen(Ear::default(), vec![play(at, echo)], HashMap::new(), 2.0)
    }

    fn energy(s: &[[f32; 2]], ear: usize) -> f32 {
        s.iter().map(|x| x[ear] * x[ear]).sum()
    }

    /// Roughly where a sound's energy sits (Hz).
    fn brightness(s: &[[f32; 2]], ear: usize) -> f32 {
        let slope: f32 = s.windows(2).map(|w| (w[1][ear] - w[0][ear]).powi(2)).sum();
        (slope / energy(s, ear).max(1e-12)).sqrt() * RATE as f32 / TAU
    }

    fn arrives(s: &[[f32; 2]], ear: usize) -> usize {
        let peak = s.iter().fold(0.0f32, |m, x| m.max(x[ear].abs()));
        s.iter().position(|x| x[ear].abs() > peak * 0.1).unwrap()
    }

    #[test]
    fn far_sounds_are_quieter_duller_and_later() {
        let heard: Vec<_> = [2.0, 10.0, 30.0, 100.0, 250.0].map(|d| at(Vec3::NEG_Z * d, 0.0)).into();
        for w in heard.windows(2) {
            assert!(energy(&w[1], 0) < energy(&w[0], 0) * 0.8, "quieter at every step, near ones too");
            assert!(brightness(&w[1], 0) < brightness(&w[0], 0) * 0.97, "duller at every step");
            assert!(arrives(&w[1], 0) > arrives(&w[0], 0) + 500);
        }
        let secs = |i: usize| arrives(&heard[i], 0) as f32 / RATE as f32;
        assert!((secs(3) - secs(0) - 98.0 / SPEED_OF_SOUND).abs() < 0.01, "sound takes its time");
        assert!(brightness(&heard[4], 0) < brightness(&heard[0], 0) * 0.25, "250 m off it's a thud");
    }

    #[test]
    fn far_sounds_are_mostly_echo() {
        let share = |d: f32| {
            let (dry, all) = (energy(&at(Vec3::NEG_Z * d, 0.0), 0), energy(&at(Vec3::NEG_Z * d, 1.0), 0));
            (all - dry) / all
        };
        let (near, far) = (share(3.0), share(150.0));
        assert!(near < 0.25, "a sound beside you is clear ({near})");
        assert!(far > 0.5 && far > near * 3.0, "one far off isn't ({far})");
    }

    #[test]
    fn you_can_tell_where_a_sound_is() {
        let right = at(Vec3::X * 12.0, 0.0);
        let (l, r) = (energy(&right, 0), energy(&right, 1));
        assert!(r > l * 10.0, "at least 10 dB louder in the near ear ({:.1} dB)", 10.0 * (r / l).log10());
        assert!(brightness(&right, 1) > brightness(&right, 0) * 1.3);
        assert!(arrives(&right, 0) > arrives(&right, 1) + 15, "and sooner");
        let left = at(Vec3::NEG_X * 12.0, 0.0);
        assert!(energy(&left, 0) > energy(&left, 1) * 10.0);
        let (ahead, behind) = (at(Vec3::NEG_Z * 12.0, 0.0), at(Vec3::Z * 12.0, 0.0));
        assert!((energy(&ahead, 0) / energy(&ahead, 1) - 1.0).abs() < 0.01, "ahead is central");
        assert!(brightness(&behind, 0) < brightness(&ahead, 0) * 0.9, "behind is duller");
    }

    #[test]
    fn walls_muffle() {
        let open = play(Vec3::NEG_Z * 12.0, 0.0);
        let mut shut = open.clone();
        shut.place.as_mut().unwrap().muffled = 1.0;
        let [open, shut] = [open, shut].map(|p| listen(Ear::default(), vec![p], HashMap::new(), 1.0));
        assert!(energy(&shut, 0) < energy(&open, 0) * 0.3 && brightness(&shut, 0) < brightness(&open, 0) * 0.4);
    }

    #[test]
    fn a_pile_of_explosions_doesnt_clip() {
        let loud = Play { gain: 1.3, punch: 1.0, ..play(Vec3::NEG_Z * 2.0, 1.0) };
        let s = listen(Ear::default(), vec![loud; 20], HashMap::new(), 3.0);
        let peak = s.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((0.5..1.0).contains(&peak), "peak {peak}");
        let tail = energy(&s[s.len() - RATE as usize / 4..], 0);
        assert!(tail < 1e-2, "and the echo dies away ({tail})");
    }

    #[test]
    fn a_big_bang_pushes_the_rest_down() {
        let hum = Loop { samples: burst(1.0), place: None, gain: 0.1, speed: 1.0, echo: 0.0, in_time: false };
        let desk = Desk::default();
        desk.send(Ear::default(), vec![], HashMap::from([(1, hum.clone())]));
        let mut m = desk.decoder();
        (0..50).for_each(|_| m.render());
        let level = |m: &Mixer| m.voices.iter().find(|v| v.key == Some(1)).unwrap().now.unwrap().0[0];
        let before = level(&m);
        // (Silent, so only the push is measured.)
        let bang = Play { samples: vec![0.0; 1000].into(), place: None, punch: 1.0, gain: 1.0, ..play(Vec3::ZERO, 0.0) };
        desk.send(Ear::default(), vec![bang], HashMap::from([(1, hum)]));
        m.render();
        assert!(level(&m) < before * 0.5, "{} -> {}", before, level(&m));
        (0..250).for_each(|_| m.render());
        assert!(level(&m) > before * 0.95, "and comes back");
    }

    #[test]
    fn quiet_things_make_room_for_loud_ones() {
        let level = |plays: Vec<Play>| {
            let desk = Desk::default();
            desk.send(Ear::default(), plays, HashMap::new());
            let mut m = desk.decoder();
            (0..10).for_each(|_| m.render());
            m.voices[0].now.unwrap().0[0]
        };
        let quiet = Play { place: None, gain: 0.1, ..play(Vec3::ZERO, 0.1) };
        let loud = Play { place: None, gain: 1.0, ..play(Vec3::ZERO, 0.1) };
        let (alone, beside) = (level(vec![quiet.clone()]), level(vec![quiet.clone(), loud.clone()]));
        assert!(beside < alone * 0.6, "{alone} -> {beside}");
        assert!((level(vec![loud.clone()]) - level(vec![loud, quiet])).abs() < 1e-3, "not the other way about");
    }

    #[test]
    fn loops_start_and_stop_without_a_click() {
        // A steady level would jump if it were cut in or out.
        let hum = Loop { samples: vec![0.5; 4000].into(), place: None, gain: 1.0, speed: 1.0, echo: 0.0, in_time: false };
        let desk = Desk::default();
        desk.send(Ear::default(), vec![], HashMap::from([(7, hum)]));
        let mut m = desk.decoder();
        let mut heard: Vec<f32> = (0..20_000).map(|_| m.next().unwrap()).step_by(2).collect();
        assert!(heard.last().unwrap().abs() > 0.15);
        desk.send(Ear::default(), vec![], HashMap::new());
        heard.extend((0..20_000).map(|_| m.next().unwrap()).step_by(2));
        assert!(heard.last().unwrap().abs() < 1e-3 && m.voices.is_empty());
        let jump = heard.windows(2).fold(0.0f32, |j, w| j.max((w[1] - w[0]).abs()));
        assert!(jump < 0.02, "a jump of {jump}");
    }

    /// Layers brought in at different moments are still together.
    #[test]
    fn music_keeps_time() {
        let layer = Loop { samples: vec![0.2; 5_000].into(), place: None, gain: 1.0, speed: 0.5, echo: 0.0, in_time: true };
        let desk = Desk::default();
        desk.send(Ear::default(), vec![], HashMap::from([(1, layer.clone())]));
        let mut m = desk.decoder();
        (0..BLOCK * 2 * 7).for_each(|_| _ = m.next());
        desk.send(Ear::default(), vec![], HashMap::from([(1, layer.clone()), (2, layer)]));
        (0..BLOCK * 2 * 30).for_each(|_| _ = m.next());
        assert_eq!(m.voices.len(), 2);
        assert!((m.voices[0].pos - m.voices[1].pos).abs() < 1.0, "{} {}", m.voices[0].pos, m.voices[1].pos);
    }

    #[test]
    fn the_quietest_gives_way() {
        let far = play(Vec3::NEG_Z * 60.0, 0.0);
        let desk = Desk::default();
        desk.send(Ear::default(), vec![far; MAX_VOICES + 10], HashMap::new());
        let mut m = desk.decoder();
        m.render();
        assert_eq!(m.voices.len(), MAX_VOICES);
        desk.send(Ear::default(), vec![play(Vec3::NEG_Z * 2.0, 0.0)], HashMap::new());
        m.render();
        assert_eq!(m.voices.len(), MAX_VOICES);
        assert!(m.voices.iter().any(|v| v.place.unwrap().at.z == -2.0), "the near one got in");
    }

    /// `cargo test -p client mixing_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mixing_cost() {
        let p = Play { samples: burst(6.0), ..play(Vec3::NEG_Z * 20.0, 1.0) };
        let start = std::time::Instant::now();
        listen(Ear::default(), vec![p; MAX_VOICES], HashMap::new(), 5.0);
        println!("{MAX_VOICES} sounds at once: {:.1}% of a core", start.elapsed().as_secs_f32() / 5.0 * 100.0);
    }
}

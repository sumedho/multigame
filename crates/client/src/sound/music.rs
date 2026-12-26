//! The music: one eight-bar piece in D minor, in four layers that all loop together, so any of
//! them can come and go without missing a beat. The game brings them in as tickets run out: a held
//! chord, then a pulse, then drums, then brass. Synthesised, like every other sound.

use core::f32::consts::TAU;

use super::mixer::RATE;
use super::synth::Synth;

/// Written at half the mixer's rate and played at half speed (nothing in it is above 5 kHz).
const RATE_HERE: f32 = RATE as f32 / 2.0;
pub const SPEED: f32 = 0.5;

/// Samples to a sixteenth (at 104 beats a minute); the piece is eight bars of sixteen.
const STEP: usize = 3_180;
const BAR: usize = STEP * 16;
const BARS: usize = 8;
const LEN: usize = BAR * BARS;

/// Semitones above the D below middle C (146.8 Hz).
fn pitch(semitones: i32) -> f32 {
    146.83 * 2f32.powf(semitones as f32 / 12.0)
}

/// Each bar's bass note and the rest of its chord: Dm, Dm, Bb, F, Gm, Dm, Bb, A.
const CHORDS: [(i32, [i32; 3]); BARS] = [
    (-12, [0, 3, 7]),
    (-12, [0, 3, 7]),
    (-16, [-4, 0, 3]),
    (-9, [-2, 3, 7]),
    (-7, [-2, 1, 5]),
    (-12, [0, 3, 7]),
    (-16, [-4, 0, 3]),
    (-17, [-5, -1, 2]),
];

/// The brass's tune: (bar, step, length in steps, semitones).
const TUNE: [(usize, usize, usize, i32); 14] = [
    (0, 0, 12, 12),
    (0, 12, 4, 10),
    (1, 0, 16, 7),
    (2, 0, 12, 8),
    (2, 12, 4, 7),
    (3, 0, 16, 3),
    (4, 0, 8, 5),
    (4, 8, 8, 10),
    (5, 0, 16, 7),
    (6, 0, 8, 8),
    (6, 8, 8, 12),
    (7, 0, 8, 14),
    (7, 8, 6, 11),
    (7, 14, 2, 11),
];

/// Add a note, wrapping round the end of the piece, so that it loops without a seam.
fn add(out: &mut [f32], from: usize, count: usize, mut f: impl FnMut(f32) -> f32) {
    let n = out.len();
    for i in 0..count {
        out[(from + i) % n] += f(i as f32 / RATE_HERE);
    }
}

/// A bright, hollow tone: `bright` (0..1) is how strong its overtones are.
fn reed(freq: f32, t: f32, bright: f32) -> f32 {
    let mut level = 1.0;
    let mut sum = 0.0;
    for h in 1..=7 {
        sum += (TAU * freq * h as f32 * t).sin() * level / h as f32;
        level *= bright;
    }
    sum
}

/// A held chord, each swelling into the next.
pub fn pad() -> Vec<f32> {
    let mut out = vec![0.0; LEN];
    let secs = BAR as f32 / RATE_HERE;
    let tail = 1.1;
    for (bar, (bass, chord)) in CHORDS.iter().enumerate() {
        for (note, level) in [(*bass, 0.9)].into_iter().chain(chord.iter().map(|n| (*n, 0.42))) {
            let f = pitch(note);
            add(&mut out, bar * BAR, ((secs + tail) * RATE_HERE) as usize, |t| {
                let env = (t / tail).min(1.0) * ((secs + tail - t) / tail).min(1.0);
                // (Two a hair apart, so it breathes.)
                (reed(f * 0.9985, t, 0.62) + reed(f * 1.0017, t, 0.62)) * 0.5 * level * env * env
            });
        }
    }
    out
}

/// A muttering bass: sixteenths, leaning on every third.
pub fn pulse() -> Vec<f32> {
    let mut out = vec![0.0; LEN];
    for step in 0..BARS * 16 {
        let (bar, k) = (step / 16, step % 16);
        let (bass, chord) = CHORDS[bar];
        let strong = matches!(k, 0 | 3 | 6 | 8 | 11 | 14);
        let note = if strong { bass } else if k % 4 == 2 { chord[2] - 12 } else { bass + 12 };
        let f = pitch(note);
        let (level, bright) = if strong { (1.0, 0.8) } else { (0.42, 0.6) };
        add(&mut out, step * STEP, (0.32 * RATE_HERE) as usize, |t| reed(f, t, bright * (-t / 0.15).exp()) * level * (t / 0.004).min(1.0) * (-t / 0.09).exp());
    }
    out
}

/// Big skin drums, and a tick of metal over them.
pub fn drums(s: &mut Synth) -> Vec<f32> {
    let mut out = vec![0.0; LEN];
    for step in 0..BARS * 16 {
        let (bar, k) = (step / 16, step % 16);
        // The last bar rolls back round to the first.
        let hit = match k {
            0 => 1.0,
            6 => 0.62,
            8 => 0.45,
            11 => 0.7,
            _ if bar == BARS - 1 && k > 11 => 0.5 + 0.12 * (k - 11) as f32,
            14 if bar % 2 == 1 => 0.5,
            _ => 0.0,
        };
        if hit > 0.0 {
            let mut dull = 0.0;
            let low = if hit > 0.6 { 74.0 } else { 98.0 };
            add(&mut out, step * STEP, (0.9 * RATE_HERE) as usize, |t| {
                // A skin's pitch falls as it's struck.
                let phase = TAU * (low * t + 2.6 * (1.0 - (-t / 0.03).exp()));
                dull += (s.noise() - dull) * 0.16;
                let end = ((0.9 - t) / 0.2).min(1.0);
                hit * end * (phase.sin() * (-t / 0.24).exp() + (phase * 1.59).sin() * 0.35 * (-t / 0.10).exp() + dull * 1.6 * (-t / 0.025).exp())
            });
        }
        let tick = if k % 4 == 2 { 0.10 } else if k % 2 == 0 { 0.05 } else { 0.03 };
        let mut last = 0.0;
        add(&mut out, step * STEP, (0.05 * RATE_HERE) as usize, |t| {
            let w = s.noise();
            let high = w - core::mem::replace(&mut last, w);
            high * tick * (-t / 0.012).exp()
        });
    }
    out
}

/// A note on massed brass: it opens up as it's blown.
fn blow(out: &mut [f32], from: usize, secs: f32, freq: f32, level: f32) {
    let tail = 0.18;
    for apart in [0.997, 1.0, 1.0035] {
        add(out, from, ((secs + tail) * RATE_HERE) as usize, |t| {
            let env = (t / 0.07).min(1.0) * ((secs + tail - t) / tail).clamp(0.0, 1.0);
            let shake = 1.0 + 0.003 * (TAU * 5.2 * t).sin() * (t / 0.5).min(1.0) / (1.0 + t);
            reed(freq * apart * shake, t, 0.55 + 0.35 * (t / 0.25).min(1.0) * (-t / 2.5).exp()) * env * level / 3.0
        });
    }
}

/// The tune, in octaves.
pub fn brass() -> Vec<f32> {
    let mut out = vec![0.0; LEN];
    for (bar, step, steps, note) in TUNE {
        let (from, secs) = (bar * BAR + step * STEP, (steps * STEP) as f32 / RATE_HERE - 0.05);
        blow(&mut out, from, secs, pitch(note), 0.8);
        blow(&mut out, from, secs, pitch(note - 12), 1.0);
    }
    out
}

/// A short piece to be played once, at the mixer's own rate: chords of brass over drum hits.
/// (start, length, notes, drum), in seconds.
fn sting(s: &mut Synth, parts: &[(f32, f32, &[i32], f32)]) -> Vec<f32> {
    let end = parts.iter().map(|p| p.0 + p.1).fold(0.0, f32::max) + 1.0;
    let mut out = vec![0.0; (end * RATE_HERE) as usize];
    let n = out.len();
    for &(at, secs, notes, drum) in parts {
        let from = (at * RATE_HERE) as usize;
        for note in notes {
            blow(&mut out, from, secs, pitch(*note), 1.0 / (notes.len() as f32).sqrt());
        }
        if drum > 0.0 {
            let mut dull = 0.0;
            add(&mut out[..n], from, (1.0 * RATE_HERE) as usize, |t| {
                let phase = TAU * (70.0 * t + 2.6 * (1.0 - (-t / 0.03).exp()));
                dull += (s.noise() - dull) * 0.16;
                drum * (phase.sin() * 1.5 * (-t / 0.28).exp() + dull * 2.0 * (-t / 0.03).exp()) * ((1.0 - t) / 0.2).min(1.0)
            });
        }
    }
    // Up to the mixer's rate.
    (0..n * 2 - 1).map(|i| if i % 2 == 0 { out[i / 2] } else { (out[i / 2] + out[i / 2 + 1]) * 0.5 }).collect()
}

/// It's won: D minor turns to D major.
pub fn victory(s: &mut Synth) -> Vec<f32> {
    sting(s, &[
        (0.0, 0.42, &[-12, 0, 7], 1.0),
        (0.58, 0.20, &[-12, 0, 7], 0.6),
        (0.87, 0.24, &[-12, 0, 7], 0.6),
        (1.15, 1.05, &[-16, -4, 3, 8], 1.0),
        (2.31, 1.05, &[-14, -2, 5, 10], 1.0),
        (3.46, 3.4, &[-12, 0, 4, 7, 12], 1.3),
    ])
}

/// It's lost: down, step by step, to the bottom.
pub fn defeat(s: &mut Synth) -> Vec<f32> {
    sting(s, &[
        (0.0, 1.05, &[-12, 0, 3], 1.0),
        (1.15, 1.05, &[-14, -2, 1], 0.7),
        (2.31, 1.05, &[-16, -4, 0], 0.7),
        (3.46, 3.4, &[-24, -12, -5, -12], 1.1),
    ])
}

/// The last push: two rising blasts on a horn.
pub fn horn(s: &mut Synth) -> Vec<f32> {
    sting(s, &[(0.0, 0.5, &[-12, -5], 0.9), (0.66, 1.5, &[-12, 0, -5], 1.2)])
}

/// How loud each layer should be (pad, pulse, drums, brass; 0..1).
pub fn levels(story: &crate::story::Story) -> [f32; 4] {
    if story.loser.is_some() {
        return [0.0; 4]; // (The victory or defeat piece plays.)
    }
    let ramp = |from: f32, to: f32| ((story.tension - from) / (to - from)).clamp(0.0, 1.0);
    // A little to open the round with, dying away as everyone gets where they're going.
    let opening = (1.0 - (story.since_start - 14.0) / 8.0).clamp(0.0, 1.0) * if story.tension < 0.1 { 1.0 } else { 0.0 };
    let push = if story.last_push { 1.0 } else { 0.0 };
    [ramp(0.35, 0.6).max(opening * 0.8), ramp(0.55, 0.78).max(opening * 0.6), push, push * ramp(0.86, 0.93)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::Story;

    #[test]
    fn it_builds_as_the_round_runs_out() {
        let at = |tension, last_push| levels(&Story { tension, last_push, since_start: 100.0, ..Default::default() });
        assert_eq!(at(0.2, false), [0.0; 4], "nothing for a while");
        let steps = [at(0.45, false), at(0.7, false), at(0.82, true), at(0.95, true)];
        for w in steps.windows(2) {
            assert!(w[0].iter().sum::<f32>() < w[1].iter().sum::<f32>());
            assert!(w[0].iter().zip(&w[1]).all(|(a, b)| a <= b));
        }
        assert_eq!(steps[3], [1.0; 4]);
        let over = Story { loser: Some(shared::conquest::Team::Ember), tension: 1.0, ..Default::default() };
        assert_eq!(levels(&over), [0.0; 4]);
        assert!(levels(&Story::default())[0] > 0.0, "and it opens the round");
    }

    /// All as long as each other, or they'd drift apart; and no click where they loop.
    #[test]
    fn the_layers_fit_together() {
        for (name, s) in [("pad", pad()), ("pulse", pulse()), ("drums", drums(&mut Synth::new(1))), ("brass", brass())] {
            assert_eq!(s.len(), LEN, "{name}");
            let most = s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!((s[LEN - 1] - s[0]).abs() <= most, "{name} clicks");
            assert!(s.iter().all(|x| x.is_finite()));
        }
        assert!(TUNE.iter().all(|(bar, step, steps, _)| *bar < BARS && step + steps <= 16));
    }
}

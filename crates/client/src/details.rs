//! Modelled details on the buildings: plinths, bands and roof edges, ribs and piers, downpipes,
//! louvres, lamps, painted numbers, containers' rails and doors. Cosmetic only: collision and
//! shots use the blocks' boxes, so nothing stands more than [`MAX_PROUD`] off a wall.
//!
//! Everything is a thin box on a [`Face`] of a building, placed in metres along it and up it. A
//! box belongs to the block it's on, so it goes when that piece of wall does; strips are cut to
//! the pieces they run across, and everything keeps clear of doors and windows. They're all drawn
//! with one material, coloured by vertex (`chunks::Look::Detail`), except what glows.

use bevy::prelude::*;
use shared::level::{self, Aabb, Block};
use shared::map::{StructureJson, StructureKind};

/// The furthest anything stands off the block it's on (m).
pub const MAX_PROUD: f32 = 0.14;

/// A box on a block: `color` paints it (`None`: it's a light).
#[derive(Clone, Copy, Debug)]
pub struct Detail {
    pub block: usize,
    pub center: Vec3,
    pub size: Vec3,
    pub color: Option<Color>,
}

const STEEL: Color = Color::srgb(0.27, 0.30, 0.33);
const DARK: Color = Color::srgb(0.16, 0.18, 0.20);
const CONCRETE: Color = Color::srgb(0.47, 0.46, 0.44);
const PALE: Color = Color::srgb(0.74, 0.71, 0.65);
const WHITE: Color = Color::srgb(0.86, 0.86, 0.82);
const YELLOW: Color = Color::srgb(0.88, 0.68, 0.16);
const STRIPE: Color = Color::srgb(0.25, 0.46, 0.44);
const RIB_GREEN: Color = Color::srgb(0.34, 0.41, 0.37);
const RUST: Color = Color::srgb(0.45, 0.31, 0.22);

/// One flat side of a building: `start` is its bottom corner (at the floor's height), `along` runs
/// the length of it and `out` faces away from it.
#[derive(Clone, Copy)]
struct Face {
    start: Vec3,
    along: Vec3,
    out: Vec3,
    len: f32,
}

impl Face {
    fn at(&self, a: f32, y: f32) -> Vec3 {
        self.start + self.along * a + Vec3::Y * y
    }

    /// A box's span along the face and up it: (from, to), (from, to).
    fn span(&self, b: &Aabb) -> ((f32, f32), (f32, f32)) {
        let (p, q) = ((b.min - self.start).dot(self.along), (b.max - self.start).dot(self.along));
        ((p.min(q), p.max(q)), (b.min.y - self.start.y, b.max.y - self.start.y))
    }

    /// Whether a box has a side in the plane of this face, facing the same way.
    fn flush(&self, b: &Aabb) -> bool {
        let plane = self.start.dot(self.out);
        (b.min.dot(self.out).max(b.max.dot(self.out)) - plane).abs() < 0.02
    }

    /// The way that's right for someone looking at the face.
    fn reads_forward(&self) -> bool {
        (-self.out).cross(Vec3::Y).dot(self.along) > 0.0
    }
}

/// `from..to` less each of `cuts`.
fn less(from: f32, to: f32, cuts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut left = vec![(from, to)];
    for &(a, b) in cuts {
        left = left.into_iter().flat_map(|(p, q)| [(p, q.min(a)), (p.max(b), q)]).filter(|(p, q)| q - p > 0.03).collect();
    }
    left
}

/// Puts details on one building.
struct Painter<'a> {
    /// The blocks near the building, with their index in the level.
    near: Vec<(usize, Aabb, u8)>,
    /// Its doors and windows, with their frames.
    holes: Vec<Aabb>,
    out: &'a mut Vec<Detail>,
}

impl Painter<'_> {
    fn block_at(&self, p: Vec3) -> Option<usize> {
        self.near.iter().find(|(_, b, _)| p.cmpge(b.min - 0.001).all() && p.cmple(b.max + 0.001).all()).map(|(i, ..)| *i)
    }

    /// The openings in a face, as spans along it and up it.
    fn openings(&self, f: &Face) -> Vec<((f32, f32), (f32, f32))> {
        self.holes
            .iter()
            .filter(|h| {
                let depth = |v: Vec3| (v - f.start).dot(f.out);
                let (p, q) = (depth(h.min), depth(h.max));
                p.min(q) < 0.02 && p.max(q) > -0.02
            })
            .map(|h| f.span(h))
            .collect()
    }

    fn push(&mut self, f: &Face, block: usize, (a0, a1): (f32, f32), (y0, y1): (f32, f32), proud: f32, color: Option<Color>) {
        // Sunk a little into the wall, so there's no gap.
        const SUNK: f32 = 0.02;
        let proud = proud.min(MAX_PROUD);
        let center = f.at((a0 + a1) / 2.0, (y0 + y1) / 2.0) + f.out * (proud - SUNK) / 2.0;
        let size = f.along.abs() * (a1 - a0) + Vec3::Y * (y1 - y0) + f.out.abs() * (proud + SUNK);
        self.out.push(Detail { block, center, size, color });
    }

    /// A box on the face, centred at (`a`, `y`), `w` x `h`: only if there's wall behind all of it
    /// and it's clear of the openings.
    fn plate(&mut self, f: &Face, (a, y): (f32, f32), (w, h): (f32, f32), proud: f32, color: Option<Color>) -> bool {
        let behind = |da: f32, dy: f32| f.at(a + da * (w / 2.0 - 0.01), y + dy * (h / 2.0 - 0.01)) - f.out * 0.05;
        let backed = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].iter().all(|&(p, q)| self.block_at(behind(p, q)).is_some());
        let clear = self.openings(f).iter().all(|&((a0, a1), (y0, y1))| a + w / 2.0 < a0 || a - w / 2.0 > a1 || y + h / 2.0 < y0 || y - h / 2.0 > y1);
        match self.block_at(behind(0.0, 0.0)) {
            Some(block) if backed && clear => {
                self.push(f, block, (a - w / 2.0, a + w / 2.0), (y - h / 2.0, y + h / 2.0), proud, color);
                true
            }
            _ => false,
        }
    }

    /// A strip the length of the face, from `y0` to `y1`: a piece on each block it crosses.
    fn strip(&mut self, f: &Face, up: (f32, f32), proud: f32, color: Color) {
        self.band(f, up, proud, Some(color));
    }

    /// A thin line of light the length of the face at `y`: it takes the colour of whoever holds
    /// the nearest point (`conquest::light_up`), so a building shows whose ground it's on.
    fn light_line(&mut self, f: &Face, y: f32, proud: f32) {
        self.band(f, (y, y + 0.11), proud, None);
    }

    fn band(&mut self, f: &Face, (y0, y1): (f32, f32), proud: f32, color: Option<Color>) {
        let cuts: Vec<_> = self.openings(f).into_iter().filter(|(_, (h0, h1))| *h0 < y1 && *h1 > y0).map(|(a, _)| a).collect();
        for (i, b, _) in self.near.clone() {
            let ((a0, a1), (b0, b1)) = f.span(&b);
            if !f.flush(&b) || a1 < 0.01 || a0 > f.len - 0.01 || b0 > y0 + 0.02 || b1 < y1 - 0.02 {
                continue;
            }
            for (p, q) in less(a0.max(0.0), a1.min(f.len), &cuts) {
                // Round the corner, to meet the next face's.
                let p = if p < 0.01 { p - proud } else { p };
                let q = if q > f.len - 0.01 { q + proud } else { q };
                self.push(f, i, (p, q), (y0, y1), proud, color);
            }
        }
    }

    /// An upright `w` wide centred at `a`, from `y0` to `y1`: not where it'd cross an opening.
    fn rib(&mut self, f: &Face, a: f32, w: f32, (y0, y1): (f32, f32), proud: f32, color: Color) -> bool {
        let (p, q) = (a - w / 2.0, a + w / 2.0);
        if self.openings(f).iter().any(|&((a0, a1), (h0, h1))| a0 < q && a1 > p && h0 < y1 && h1 > y0) {
            return false;
        }
        for (i, b, _) in self.near.clone() {
            let ((a0, a1), (b0, b1)) = f.span(&b);
            // (On whichever piece its middle is on, where it straddles a seam.)
            if !f.flush(&b) || a0 > a || a1 <= a {
                continue;
            }
            let (lo, hi) = (b0.max(y0), b1.min(y1));
            if hi - lo > 0.05 {
                self.push(f, i, (if p < 0.01 { p - proud } else { p }, if q > f.len - 0.01 { q + proud } else { q }), (lo, hi), proud, Some(color));
            }
        }
        true
    }

    /// Ribs every `every` metres or so, evenly spaced, not at the ends.
    fn ribs(&mut self, f: &Face, every: f32, w: f32, y: (f32, f32), proud: f32, color: Color) {
        let n = (f.len / every).round().max(1.0) as usize;
        for k in 1..n {
            self.rib(f, f.len * k as f32 / n as f32, w, y, proud, color);
        }
    }

    /// Piers at both ends.
    fn corners(&mut self, f: &Face, w: f32, y: (f32, f32), proud: f32, color: Color) {
        self.rib(f, w / 2.0, w, y, proud, color);
        self.rib(f, f.len - w / 2.0, w, y, proud, color);
    }

    /// A downpipe with brackets, a hopper at the top and a shoe at the bottom.
    fn pipe(&mut self, f: &Face, a: f32, (y0, y1): (f32, f32), color: Color) {
        if self.rib(f, a, 0.11, (y0, y1), 0.12, color) {
            self.plate(f, (a, y1 - 0.12), (0.28, 0.24), 0.135, Some(color));
            self.plate(f, (a, y0 + 0.08), (0.17, 0.16), 0.135, Some(color));
            let mut y = y0 + 1.2;
            while y < y1 - 0.6 {
                self.plate(f, (a, y), (0.22, 0.06), 0.13, Some(DARK));
                y += 1.6;
            }
        }
    }

    /// A louvred vent.
    fn louvre(&mut self, f: &Face, at: (f32, f32), (w, h): (f32, f32), frame: Color) {
        if !self.plate(f, at, (w, h), 0.05, Some(frame)) {
            return;
        }
        self.plate(f, at, (w - 0.12, h - 0.12), 0.055, Some(DARK));
        let n = ((h - 0.12) / 0.13).round().max(2.0) as usize;
        for k in 0..n {
            let y = at.1 - (h - 0.12) / 2.0 + (h - 0.12) * (k as f32 + 0.5) / n as f32;
            self.plate(f, (at.0, y), (w - 0.12, 0.05), 0.085, Some(frame));
        }
    }

    /// A lamp in a housing.
    fn lamp(&mut self, f: &Face, at: (f32, f32), w: f32) {
        if self.plate(f, at, (w + 0.12, 0.2), 0.10, Some(DARK)) {
            self.plate(f, (at.0, at.1 - 0.02), (w, 0.09), 0.125, None);
        }
    }

    /// Lamps over the doors in a face (the openings that reach the floor and aren't too wide).
    fn door_lamps(&mut self, f: &Face) {
        for ((a0, a1), (y0, y1)) in self.openings(f) {
            if y0 < 0.3 && y1 > 2.0 && a1 - a0 < 5.0 {
                self.lamp(f, ((a0 + a1) / 2.0, y1 + 0.2), 0.7);
            }
        }
    }

    /// Yellow and black posts either side of the wide doors.
    fn door_posts(&mut self, f: &Face, height: f32) {
        for ((a0, a1), (y0, _)) in self.openings(f) {
            if y0 > 0.3 || a1 - a0 < 2.9 {
                continue;
            }
            for a in [a0 - 0.16, a1 + 0.16] {
                let n = (height / 0.3).round() as usize;
                for k in 0..n {
                    self.plate(f, (a, (k as f32 + 0.5) * 0.3), (0.26, 0.3), 0.10, Some(if k % 2 == 0 { YELLOW } else { DARK }));
                }
            }
        }
    }

    /// A painted number, its middle at (`a`, `y`), `h` tall.
    fn number(&mut self, f: &Face, (a, y): (f32, f32), h: f32, number: u32, color: Color) {
        // Which of the strokes (top, upper left, upper right, middle, lower left, lower right,
        // bottom) each digit has.
        const DIGITS: [u8; 10] = [0b1110111, 0b0010010, 0b1011101, 0b1011011, 0b0111010, 0b1101011, 0b1101111, 0b1010010, 0b1111111, 0b1111011];
        let digits = format!("{number:02}");
        let (w, t) = (h * 0.5, h * 0.15);
        let pitch = w + t * 1.3;
        let right = if f.reads_forward() { 1.0 } else { -1.0 };
        for (k, d) in digits.bytes().enumerate() {
            let mid = (k as f32 - (digits.len() - 1) as f32 / 2.0) * pitch;
            let strokes = [
                (0.0, h / 2.0 - t / 2.0, w, t),
                (-w / 2.0 + t / 2.0, h / 4.0, t, h / 2.0),
                (w / 2.0 - t / 2.0, h / 4.0, t, h / 2.0),
                (0.0, 0.0, w, t),
                (-w / 2.0 + t / 2.0, -h / 4.0, t, h / 2.0),
                (w / 2.0 - t / 2.0, -h / 4.0, t, h / 2.0),
                (0.0, -h / 2.0 + t / 2.0, w, t),
            ];
            for (s, (dx, dy, sw, sh)) in strokes.into_iter().enumerate() {
                if DIGITS[(d - b'0') as usize] & (1 << (6 - s)) != 0 {
                    self.plate(f, (a + right * (mid + dx), y + dy), (sw, sh), 0.015, Some(color));
                }
            }
        }
    }

    /// A light fitting on the underside of the floor or roof above `at`, long along `along`.
    fn ceiling_light(&mut self, at: Vec3, along: Vec3) {
        let Some(block) = self.block_at(at + Vec3::Y * 0.05) else {
            return;
        };
        let across = Vec3::new(along.z.abs(), 0.0, along.x.abs());
        let along = along.abs();
        for (len, wide, deep, color) in [(1.5, 0.3, 0.06, Some(STEEL)), (1.36, 0.16, 0.085, None)] {
            let size = along * len + across * wide + Vec3::Y * deep;
            self.out.push(Detail { block, center: at - Vec3::Y * (deep / 2.0 - 0.005), size, color });
        }
    }
}

/// The four sides of a `w` x `d` box about a structure's middle, turned and put in place: facing
/// -Z, +Z, -X and +X in its own frame. `inward`: the insides of its walls, `inset` in.
fn sides(st: &StructureJson, w: f32, d: f32, inward: Option<f32>) -> [Face; 4] {
    let ground = Vec3::new(st.x, shared::terrain::height(st.x, st.z), st.z);
    let inset = inward.unwrap_or(0.0);
    let (hw, hd) = (w / 2.0 - inset, d / 2.0 - inset);
    let turn = |p: Vec3| level::turned(p, st.rot);
    let sign = if inward.is_some() { -1.0 } else { 1.0 };
    [
        (Vec3::new(-hw, 0.0, -hd), Vec3::X, Vec3::NEG_Z, 2.0 * hw),
        (Vec3::new(-hw, 0.0, hd), Vec3::X, Vec3::Z, 2.0 * hw),
        (Vec3::new(-hw, 0.0, -hd), Vec3::Z, Vec3::NEG_X, 2.0 * hd),
        (Vec3::new(hw, 0.0, -hd), Vec3::Z, Vec3::X, 2.0 * hd),
    ]
    .map(|(start, along, out, len)| Face { start: ground + turn(start), along: turn(along), out: turn(out) * sign, len })
}

/// Every building's details.
pub fn details(blocks: &[Block], openings: &[Aabb]) -> Vec<Detail> {
    let mut out = Vec::new();
    let mut numbered = 0;
    for st in &shared::map::map().structures {
        // Ruins, and what isn't a building, have dressing of their own (`dressing.rs`).
        if st.ruined || matches!(st.kind, StructureKind::Rocks | StructureKind::Ruin | StructureKind::Sandbags | StructureKind::Bridge) {
            continue;
        }
        let reach = st.footprint() + 6.0;
        let close = |p: Vec3| (p.x - st.x).abs() < reach && (p.z - st.z).abs() < reach;
        let mut p = Painter {
            near: blocks.iter().enumerate().filter(|(_, b)| !matches!(b.palette, level::PALETTE_ROCK | level::PALETTE_TRUNK) && close(b.center)).map(|(i, b)| (i, b.aabb(), b.palette)).collect(),
            holes: openings
                .iter()
                .filter(|h| close((h.min + h.max) / 2.0))
                .map(|h| {
                    // With room for its frame (`dressing::frames`).
                    let size = h.max - h.min;
                    let bar = (0.08 + 0.02 * size.x.max(size.z)).min(0.3) + 0.01;
                    let grow = if size.x > size.z { Vec3::new(bar, bar, 0.0) } else { Vec3::new(0.0, bar, bar) };
                    Aabb { min: h.min - grow, max: h.max + grow }
                })
                .collect(),
            out: &mut out,
        };
        if matches!(st.kind, StructureKind::House | StructureKind::Hab | StructureKind::Depot | StructureKind::Hangar) {
            numbered += 1;
        }
        building(&mut p, st, numbered);
    }
    out
}

fn building(p: &mut Painter, st: &StructureJson, number: u32) {
    let (w, d) = st.size();
    let faces = sides(st, w, d, None);
    let ground = Vec3::new(st.x, shared::terrain::height(st.x, st.z), st.z);
    let place = |x: f32, y: f32, z: f32| ground + level::turned(Vec3::new(x, y, z), st.rot);
    let (along_x, along_z) = (level::turned(Vec3::X, st.rot), level::turned(Vec3::Z, st.rot));
    match st.kind {
        StructureKind::House => {
            for (k, f) in faces.iter().enumerate() {
                p.strip(f, (0.0, 0.5), 0.07, CONCRETE);
                p.strip(f, (3.22, 3.46), 0.06, PALE);
                p.light_line(f, 3.29, 0.075);
                p.strip(f, (6.42, 6.62), 0.09, PALE);
                p.light_line(f, 6.47, 0.105);
                p.corners(f, 0.42, (0.5, 6.42), 0.045, PALE);
                p.door_lamps(f);
                // A pipe near one corner, a vent or two high up, and between the floors.
                p.pipe(f, if k % 2 == 0 { 0.72 } else { f.len - 0.72 }, (0.5, 6.42), STEEL);
                p.louvre(f, (if k % 2 == 0 { f.len - 0.95 } else { 0.95 }, 5.75), (0.6, 0.45), STEEL);
                p.louvre(f, (f.len * 0.5, 2.75), (0.8, 0.3), STEEL);
            }
            p.number(&faces[2], (d * 0.5 + 2.6, 2.65), 0.55, number, DARK);
            p.number(&faces[3], (d * 0.5 + 2.6, 2.65), 0.55, number, DARK);
            for f in &sides(st, w, d, Some(0.4)) {
                p.strip(f, (0.03, 0.2), 0.03, STEEL);
                p.strip(f, (2.55, 2.63), 0.05, STEEL);
            }
            for y in [3.2 - 0.3, 6.4 - 0.3] {
                for x in [-w * 0.25, w * 0.2] {
                    p.ceiling_light(place(x, y, 0.0), along_x);
                }
            }
        }
        StructureKind::Hab => {
            for (k, f) in faces.iter().enumerate() {
                p.strip(f, (0.0, 0.32), 0.06, STEEL);
                p.strip(f, (2.58, 2.78), 0.03, STRIPE);
                p.strip(f, (3.02, 3.28), 0.10, STEEL);
                p.light_line(f, 3.1, 0.115);
                p.corners(f, 0.22, (0.32, 3.0), 0.06, STEEL);
                p.door_lamps(f);
                if k < 2 {
                    // Module joints between the windows.
                    p.ribs(f, 1.2, 0.09, (0.32, 2.42), 0.045, STEEL);
                    p.pipe(f, 0.5, (0.32, 3.0), STEEL);
                }
            }
            p.louvre(&faces[1], (w * 0.5, 1.5), (1.0, 0.8), STEEL);
            for f in &faces[2..] {
                p.number(f, (0.95, 1.5), 0.6, number, STRIPE);
            }
            for f in &sides(st, w, d, Some(0.3)) {
                p.strip(f, (0.03, 0.16), 0.03, STEEL);
                p.strip(f, (2.5, 2.58), 0.05, STEEL);
            }
            for x in [-w * 0.28, 0.0, w * 0.28] {
                p.ceiling_light(place(x, 3.0, 0.0), along_x);
            }
        }
        StructureKind::Depot | StructureKind::Hangar => {
            let tall = if st.kind == StructureKind::Hangar { 8.0 } else { 6.0 };
            for (k, f) in faces.iter().enumerate() {
                p.strip(f, (0.0, 0.6), 0.07, CONCRETE);
                p.strip(f, (tall * 0.5 + 0.02, tall * 0.5 + 0.2), 0.05, RIB_GREEN);
                p.light_line(f, tall * 0.5 + 0.055, 0.105);
                // The roof's edge and the gutter under it.
                p.strip(f, (tall + 0.02, tall + 0.28), 0.12, STEEL);
                p.strip(f, (tall - 0.2, tall - 0.02), 0.08, DARK);
                p.corners(f, 0.4, (0.6, tall - 0.2), 0.10, RIB_GREEN);
                p.ribs(f, 2.0, 0.24, (0.6, tall - 0.2), 0.09, RIB_GREEN);
                p.door_lamps(f);
                p.door_posts(f, 2.4);
                if k < 2 {
                    p.pipe(f, 0.75, (0.6, tall - 0.2), STEEL);
                    p.pipe(f, f.len - 0.75, (0.6, tall - 0.2), STEEL);
                    for t in [0.2, 0.4, 0.6, 0.8] {
                        p.louvre(f, (f.len * t + 1.0, tall - 0.75), (1.2, 0.6), STEEL);
                    }
                }
            }
            if st.kind == StructureKind::Hangar {
                // Over the big doors, with a floodlight either side; and on the long sides.
                for f in &faces[2..] {
                    p.number(f, (d * 0.5, 7.1), 1.0, number, WHITE);
                    p.lamp(f, (d * 0.5 - 3.0, 6.75), 1.0);
                    p.lamp(f, (d * 0.5 + 3.0, 6.75), 1.0);
                }
            } else {
                for f in &faces[2..] {
                    p.number(f, (d * 0.6, 3.1), 1.3, number, WHITE);
                }
            }
            // Inside: columns up the walls and lights under the roof.
            for f in &sides(st, w, d, Some(0.4)) {
                // (Midway between the windows, which are every 4 m from the middle.)
                for k in -3..3 {
                    let a = f.len / 2.0 + 2.0 + 4.0 * k as f32;
                    if a > 0.5 && a < f.len - 0.5 {
                        p.rib(f, a, 0.24, (0.03, tall), 0.12, STEEL);
                    }
                }
                p.strip(f, (tall - 0.35, tall - 0.2), 0.06, STEEL);
            }
            for x in [-0.36, -0.12, 0.12, 0.36] {
                for z in [-0.22, 0.22] {
                    p.ceiling_light(place(x * w, tall, z * d), along_x);
                }
            }
            if st.kind == StructureKind::Depot {
                for x in [-0.3, 0.0, 0.3] {
                    p.ceiling_light(place(x * w, 2.9, d * 0.5 - 0.4 - 1.5), along_x);
                }
            }
        }
        StructureKind::Pillbox => {
            for f in &faces {
                p.strip(f, (0.0, 0.35), 0.08, CONCRETE);
                p.strip(f, (1.62, 1.76), 0.12, CONCRETE);
                p.corners(f, 0.5, (0.35, 2.6), 0.06, CONCRETE);
                p.door_lamps(f);
            }
            for f in &sides(st, w + 0.4, d + 0.4, None) {
                p.strip(f, (2.98, 3.15), 0.04, DARK);
            }
            p.ceiling_light(place(0.0, 2.6, 0.0), along_x);
        }
        StructureKind::Bunker => {
            for (k, f) in sides(st, 8.0, 8.0, None).iter().enumerate() {
                p.strip(f, (0.0, 0.4), 0.08, CONCRETE);
                p.strip(f, (2.82, 2.98), 0.10, STEEL);
                p.corners(f, 0.5, (0.4, 2.55), 0.09, CONCRETE);
                if k != 1 {
                    p.ribs(f, 2.6, 0.34, (0.4, 2.55), 0.08, CONCRETE);
                    p.louvre(f, (f.len * 0.5, 1.75), (1.3, 0.7), STEEL);
                    for a in [1.6, f.len - 1.6] {
                        p.plate(f, (a, 1.5), (1.0, 1.3), 0.03, Some(STEEL));
                    }
                }
            }
        }
        StructureKind::Tower => {
            for f in &sides(st, 6.0, 6.0, None) {
                p.strip(f, (0.0, 0.6), 0.09, CONCRETE);
                p.strip(f, (4.0, 4.25), 0.07, STEEL);
                p.corners(f, 0.5, (0.6, 7.5), 0.09, STEEL);
                p.ribs(f, 2.0, 0.25, (0.6, 7.5), 0.07, STEEL);
            }
        }
        StructureKind::Wall => {
            for f in &faces {
                p.strip(f, (0.0, 0.45), 0.09, CONCRETE);
                p.corners(f, 0.4, (0.45, st.h - 0.45), 0.08, CONCRETE);
                p.ribs(f, 2.8, 0.36, (0.45, st.h - 0.45), 0.08, CONCRETE);
            }
        }
        StructureKind::Compound => {
            let h = if st.h > 0.0 { st.h } else { 2.6 };
            for f in faces.iter().chain(&sides(st, w, d, Some(0.5))) {
                p.strip(f, (0.0, 0.35), 0.06, RUST);
                p.light_line(f, 0.24, 0.08);
                // Buttresses midway between the firing slots, and posts at the gate.
                let mut a = 1.4;
                while a < f.len {
                    if (a - f.len / 2.0).abs() > 2.6 {
                        p.rib(f, a, 0.3, (0.35, h - 0.12), 0.07, PALE);
                    }
                    a += 2.8;
                }
                for a in [f.len / 2.0 - 1.75 - 0.2, f.len / 2.0 + 1.75 + 0.2] {
                    p.rib(f, a, 0.4, (0.0, h - 0.12), 0.10, STEEL);
                    p.plate(f, (a, 1.9), (0.24, 0.12), 0.12, None);
                }
            }
        }
        StructureKind::Gatehouse => {
            // The guard room: a small hab, off to one side.
            let room = StructureJson { x: 0.0, z: 0.0, ..st.clone() };
            let shift = level::turned(Vec3::new(-7.5, 0.0, 0.0), st.rot) + ground - Vec3::Y * shared::terrain::height(0.0, 0.0);
            for f in &mut sides(&room, 5.0, 5.0, None) {
                f.start += shift;
                p.strip(f, (0.0, 0.32), 0.06, STEEL);
                p.strip(f, (2.58, 2.78), 0.03, STRIPE);
                p.strip(f, (3.02, 3.28), 0.10, STEEL);
                p.corners(f, 0.22, (0.32, 4.1), 0.06, STEEL);
                p.door_lamps(f);
            }
            p.ceiling_light(place(-7.5, 3.0, 0.0), along_z);
            // The beam over the road: hazard blocks along it, a sign and lamps; striped pillars.
            for f in &sides(st, 10.0, 1.0, None)[..2] {
                for k in 0..20 {
                    p.plate(f, ((k as f32 + 0.5) * 0.5, 4.92), (0.5, 0.18), 0.04, Some(if k % 2 == 0 { YELLOW } else { DARK }));
                }
                p.plate(f, (5.0, 5.32), (3.0, 0.44), 0.05, Some(WHITE));
                p.plate(f, (5.0, 5.32), (2.6, 0.12), 0.06, Some(STRIPE));
                p.lamp(f, (2.2, 5.3), 0.8);
                p.lamp(f, (7.8, 5.3), 0.8);
                for a in [0.5, 9.5] {
                    for k in 0..5 {
                        p.plate(f, (a, 0.2 + k as f32 * 0.4), (1.0, 0.4), 0.04, Some(if k % 2 == 0 { YELLOW } else { DARK }));
                    }
                }
            }
        }
        StructureKind::Mast => {
            for f in &sides(st, 2.0, 2.0, None) {
                p.corners(f, 0.2, (0.0, 11.7), 0.05, STEEL);
                for k in 0..4 {
                    p.plate(f, (1.0, 1.9 + k as f32 * 3.0), (0.1, 1.2), 0.04, None);
                }
            }
            for f in &sides(st, 0.4, 0.4, None) {
                for k in 0..6 {
                    p.plate(f, (0.2, 12.5 + k as f32), (0.4, 1.0), 0.02, Some(if k % 2 == 0 { RUST } else { WHITE }));
                }
            }
        }
        StructureKind::Containers => containers(p),
        StructureKind::Rocks | StructureKind::Ruin | StructureKind::Sandbags | StructureKind::Bridge | StructureKind::Tree => {}
    }
}

/// Containers: rails along the top and bottom, posts at the corners, and doors with locking bars
/// on the ends. Each is several blocks (they're chopped into pieces), so what's an end is worked
/// out from what's next to it.
fn containers(p: &mut Painter) {
    for (i, b, palette) in p.near.clone() {
        if palette < level::PALETTE_CONTAINER {
            continue;
        }
        let (size, mid) = (b.max - b.min, (b.min + b.max) / 2.0);
        // Its rails: the same paint, darker. (Dark enough to read on all four colours.)
        let edge = [Color::srgb(0.42, 0.17, 0.13), Color::srgb(0.14, 0.26, 0.38), Color::srgb(0.21, 0.32, 0.21), Color::srgb(0.54, 0.40, 0.15)]
            [(palette - level::PALETTE_CONTAINER) as usize % 4];
        for out in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let half = (size * out.abs()).element_sum() / 2.0;
            // Only sides you can see.
            if p.block_at(mid + out * (half + 0.05)).is_some() {
                continue;
            }
            let along = Vec3::new(out.z.abs(), 0.0, out.x.abs());
            let len = (size * along).element_sum();
            let f = Face { start: (mid + out * half - along * len / 2.0).with_y(b.min.y), along, out, len };
            if len < 1.0 {
                continue;
            }
            let (low, high) = (if size.y > 2.5 { 0.3 } else { 0.0 }, size.y);
            for y in [(low, low + 0.16), (high - 0.16, high)] {
                p.push(&f, i, (0.0, len), y, 0.05, Some(edge));
            }
            let mut ends = 0;
            for (a, dir) in [(0.09, -1.0), (len - 0.09, 1.0)] {
                if p.block_at(mid + along * dir * (len / 2.0 + 0.05)).is_none() {
                    ends += 1;
                    p.push(&f, i, (a - 0.09, a + 0.09), (low, high), 0.06, Some(edge));
                }
            }
            // The end of a container: both its corners, and about as wide as it's tall.
            if ends == 2 && (len - 2.4).abs() < 0.1 {
                let (y0, y1) = (low + 0.2, high - 0.2);
                p.push(&f, i, (len / 2.0 - 0.02, len / 2.0 + 0.02), (y0, y1), 0.02, Some(DARK));
                for a in [0.42, 0.88, len - 0.88, len - 0.42] {
                    p.push(&f, i, (a - 0.025, a + 0.025), (y0, y1), 0.08, Some(STEEL));
                    p.push(&f, i, (a - 0.05, a + 0.05), (y0 + 0.3, y0 + 0.4), 0.09, Some(DARK));
                    p.push(&f, i, (a - 0.05, a + 0.05), (y1 - 0.4, y1 - 0.3), 0.09, Some(DARK));
                }
                for a in [0.65, len - 0.65] {
                    p.push(&f, i, (a - 0.25, a + 0.25), (y0 + 0.85, y0 + 0.91), 0.10, Some(DARK));
                }
                p.push(&f, i, (len - 1.05, len - 0.25), (y1 - 0.75, y1 - 0.5), 0.03, Some(WHITE));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_sit_on_their_blocks_and_clear_of_doorways() {
        let blocks = shared::movement::level_blocks();
        let openings = level::openings();
        let all = details(blocks, &openings);
        assert!(all.len() > 1000, "only {}", all.len());
        assert!(all.iter().any(|d| d.color.is_none()), "no lamps");
        for d in &all {
            let b = blocks[d.block].aabb();
            let (min, max) = (d.center - d.size / 2.0, d.center + d.size / 2.0);
            let gap = (b.min - max).max(min - b.max).max_element();
            assert!(gap < 0.0, "{d:?} floats off its block {b:?}");
            // How far it stands off the wall: thin things, against a flat side.
            assert!(d.size.min_element() <= MAX_PROUD + 0.03, "{d:?} is too thick");
            for h in &openings {
                let (lo, hi) = (min.max(h.min + 0.01), max.min(h.max - 0.01));
                assert!(!lo.cmplt(hi).all(), "{d:?} is in the way of {h:?}");
            }
        }
    }

    #[test]
    fn numbers_read_the_right_way_round() {
        // Looking at a wall that faces -Z you look towards +Z, and right is -X.
        let f = Face { start: Vec3::ZERO, along: Vec3::X, out: Vec3::NEG_Z, len: 5.0 };
        assert!(!f.reads_forward());
        assert!(Face { out: Vec3::Z, ..f }.reads_forward());
    }

    #[test]
    fn cutting_openings_out_of_a_strip() {
        assert_eq!(less(0.0, 10.0, &[(2.0, 3.0), (9.0, 12.0)]), vec![(0.0, 2.0), (3.0, 9.0)]);
        assert!(less(2.0, 3.0, &[(1.0, 4.0)]).is_empty());
    }
}

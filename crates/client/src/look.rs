//! The scenery's colours and light in one place: ground, sky, sun, ambient light and colour grade.
//! Everything that draws the world takes them from `look()`, which goes by the map. Cosmetic only.

use bevy::prelude::*;

pub struct Look {
    /// Low and high ground, bare rock's two layers, and the sea bed / shore.
    pub grass: Vec3,
    pub high_grass: Vec3,
    pub rock: [Vec3; 2],
    pub sand: Vec3,
    /// Worn earth, and the roads.
    pub dirt: Vec3,
    pub road: Vec3,
    /// How much the ground's facets differ from each other.
    pub facets: f32,
    /// How flat-shaded the ground's triangles are (0 = smooth). A low sun needs it low: grazing
    /// light otherwise flips whole triangles between lit and dark.
    pub flatness: f32,
    /// What the ground's colour is multiplied by in its lush and dry patches (linear).
    pub lush: Vec3,
    pub dry: Vec3,
    /// The sky overhead and at the horizon (the fog's colour too, so distant things fade into it).
    pub zenith: Color,
    pub horizon: Color,
    /// Clouds in the sun and shade, and how little of the sky they cover (0.6 = scattered).
    pub cloud: [Color; 2],
    pub clear: f32,
    /// Towards the sun (not normalised; the bases are east and west, so keep a low one mostly to
    /// the north or south, or one team fights into the glare), its colour, brightness (lux), and
    /// its disc (0 = hidden).
    pub sun: Vec3,
    pub sun_color: Color,
    pub sunlight: f32,
    pub disc: f32,
    /// Ambient light from above, the horizon and the ground, and how strong it is.
    pub ambient: [Vec3; 3],
    pub ambient_strength: f32,
    /// Colour grade: saturation overall and in the shadows; contrast in shadows and midtones.
    /// (Contrast works on each colour channel by itself, so much of it turns shaded grass emerald:
    /// it crushes the red out.)
    pub saturation: f32,
    pub shadow_saturation: f32,
    pub contrast: [f32; 2],
    /// Shallow and deep water (sRGB; alpha is how solid it looks).
    pub water: [[f32; 4]; 2],
    /// How deep (m) it is before it's the deep colour, and whether that goes by its real depth even
    /// when looking across it (so shallows stay bright at a distance).
    pub water_depth: f32,
    pub clear_water: bool,
    /// How far up (m) from the water the shore is sand (about half of this), and how much damp
    /// darkens it (1 = not at all).
    pub beach: f32,
    pub damp: f32,
    /// How much of the open ground is thin and bare (0 = patches here and there).
    pub bare: f32,
    /// The mountains beyond the edge: their lower slopes and rock.
    pub mountains: [Vec3; 2],
    /// Scattered low islands out at sea instead of mountains.
    pub islands: bool,
    /// The sun's disc and glow (HDR), and the fog's tint towards it.
    pub disc_color: Vec3,
    pub sun_fog: Color,
    /// A second horizon colour on the sun's side of the sky (linear, may be over 1), and how
    /// strong it is (0 = the same horizon all round).
    pub glow: Vec4,
    /// How hazy distant scenery is, as a share of the usual.
    pub haze: f32,
    /// Saturation of the grade's highlights.
    pub highlight_saturation: f32,
    /// Modelled low-poly clouds (`clouds.rs`) instead of ones painted on the sky.
    pub cumulus: bool,
    /// How much the shadows of drifting clouds darken the ground (0 = none).
    pub cloud_shadows: f32,
    /// A ringed planet: towards it (not normalised), and its angular radius in radians (0 = none).
    pub planet: Vec4,
    /// Jagged mountains in warm light and cool shade, rather than smooth hills.
    pub craggy: bool,
    /// The one big thing on the skyline, with a gap in the mountains to see it through.
    pub landmark: Landmark,
    /// What the trees and undergrowth are, and the wildlife with them (`plants.rs`, `wildlife.rs`).
    pub flora: Flora,
    /// Where the two flagships of the battle overhead hang, Cobalt's first (`fleet.rs`): they fight
    /// harder as tickets run out.
    pub fleets: [Vec3; 2],
    /// Rolling storm clouds, rain, lightning and thunder (`storm.rs`).
    pub storm: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Landmark {
    /// A crashed capital ship to the south (`wreck.rs`).
    Wreck,
    /// A smoking volcano out at sea to the north (`volcano.rs`).
    Volcano,
    /// An orbital tether, from the sea to the north up into the clouds (`tether.rs`).
    Tether,
}

impl Landmark {
    /// Towards it from the middle of the map (its middle, not its foot).
    pub fn at(self) -> Vec3 {
        match self {
            Landmark::Wreck => crate::wreck::CENTRE + Vec3::Y * 60.0,
            Landmark::Volcano => crate::volcano::CENTRE + Vec3::Y * 170.0,
            Landmark::Tether => crate::tether::CENTRE + Vec3::Y * 160.0,
        }
    }

    /// The gap in the mountains: which way (x, z), how wide to each side (radians), and what's left
    /// of each ring's height in it.
    pub fn gap(self) -> (Vec2, f32, [f32; 3]) {
        match self {
            Landmark::Wreck => (Vec2::new(0.05, 1.0), 0.42, [0.35, 0.40, 0.42]),
            Landmark::Volcano => (Vec2::NEG_Y, 0.40, [0.0; 3]),
            Landmark::Tether => (Vec2::NEG_Y, 0.34, [0.1, 0.12, 0.2]),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flora {
    /// Umbrella trees with plum-coloured leaves.
    Plum,
    Palm,
    /// Dark, wind-bent conifers over heather.
    Pine,
}

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// What the others start from. Late summer, late in the day: straw-coloured grass, a low warm sun and long shadows.
const GOLDEN: Look = Look {
    grass: v(0.34, 0.38, 0.25),
    high_grass: v(0.45, 0.42, 0.29),
    rock: [v(0.51, 0.455, 0.40), v(0.41, 0.385, 0.37)],
    sand: v(0.60, 0.55, 0.43),
    dirt: v(0.42, 0.37, 0.295),
    road: v(0.52, 0.475, 0.395),
    facets: 0.02,
    flatness: 0.35,
    lush: v(0.82, 0.98, 0.84),
    dry: v(1.26, 1.03, 0.82),
    zenith: Color::srgb(0.27, 0.48, 0.66),
    horizon: Color::srgb(0.88, 0.83, 0.72),
    cloud: [Color::srgb(1.0, 0.95, 0.86), Color::srgb(0.73, 0.72, 0.72)],
    clear: 0.6,
    sun: v(16.0, 34.0, 54.0),
    sun_color: Color::srgb(1.0, 0.86, 0.67),
    sunlight: 14_500.0,
    disc: 1.0,
    ambient: [v(0.62, 0.66, 0.80), v(0.84, 0.79, 0.74), v(0.52, 0.45, 0.37)],
    ambient_strength: 1450.0,
    saturation: 1.02,
    shadow_saturation: 0.85,
    contrast: [1.03, 1.16],
    water: [[0.22, 0.6, 0.64, 0.7], [0.04, 0.18, 0.34, 0.94]],
    water_depth: 2.2,
    clear_water: false,
    beach: 2.0,
    damp: 0.62,
    bare: 0.0,
    mountains: [v(0.52, 0.47, 0.35), v(0.52, 0.47, 0.46)],
    islands: false,
    disc_color: v(9.0, 7.6, 5.6),
    sun_fog: Color::srgba(1.0, 0.88, 0.7, 0.35),
    glow: Vec4::ZERO,
    haze: 1.0,
    highlight_saturation: 0.9,
    cumulus: false,
    cloud_shadows: 0.0,
    planet: Vec4::ZERO,
    craggy: false,
    landmark: Landmark::Wreck,
    flora: Flora::Plum,
    fleets: [v(-430.0, 300.0, -480.0), v(190.0, 300.0, -615.0)],
    storm: false,
};

/// A blazing sunset on another world: a low gold sun, violet shadows, a sky from ember orange on
/// the sun's side to dusky blue on the other, a ringed planet, and a fallen ship on the skyline.
/// The ground stays fairly quiet, so people stand out against it.
const SUNSET: Look = Look {
    grass: v(0.34, 0.39, 0.25),
    high_grass: v(0.47, 0.44, 0.29),
    rock: [v(0.55, 0.44, 0.39), v(0.42, 0.355, 0.36)],
    zenith: Color::srgb(0.07, 0.34, 0.60),
    horizon: Color::srgb(0.84, 0.74, 0.72),
    cloud: [Color::srgb(1.12, 0.90, 0.70), Color::srgb(0.46, 0.45, 0.60)],
    flatness: 0.08,
    sun: v(16.0, 23.0, 54.0),
    sun_color: Color::srgb(1.0, 0.76, 0.50),
    sunlight: 30_000.0,
    ambient: [v(0.54, 0.63, 0.82), v(0.80, 0.74, 0.76), v(0.54, 0.44, 0.38)],
    ambient_strength: 2200.0,
    saturation: 1.14,
    shadow_saturation: 0.74,
    mountains: [v(0.50, 0.42, 0.34), v(0.50, 0.38, 0.38)],
    disc_color: v(16.0, 9.0, 4.2),
    sun_fog: Color::srgba(1.0, 0.70, 0.42, 0.45),
    glow: Vec4::new(1.9, 0.72, 0.24, 0.95),
    highlight_saturation: 1.1,
    cumulus: true,
    cloud_shadows: 0.45,
    planet: Vec4::new(-0.30, 0.42, -0.90, 0.115),
    craggy: true,
    ..GOLDEN
};

/// A blazing tropical day: a high white sun, a deep blue sky with towering clouds, pale beaches,
/// bright green palms and glassy turquoise water, open sea to the horizon, and a volcano smoking
/// beyond the mouth of the lagoon.
const TROPICAL: Look = Look {
    grass: v(0.29, 0.40, 0.21),
    high_grass: v(0.37, 0.44, 0.26),
    rock: [v(0.66, 0.60, 0.53), v(0.52, 0.49, 0.47)],
    sand: v(0.80, 0.73, 0.59),
    dirt: v(0.62, 0.54, 0.41),
    road: v(0.70, 0.63, 0.50),
    lush: v(0.78, 0.98, 0.74),
    dry: v(1.18, 1.05, 0.86),
    zenith: Color::srgb(0.03, 0.31, 0.72),
    horizon: Color::srgb(0.66, 0.84, 0.92),
    cloud: [Color::srgb(1.18, 1.16, 1.12), Color::srgb(0.72, 0.81, 0.92)],
    flatness: 0.2,
    sun: v(14.0, 52.0, 38.0),
    sun_color: Color::srgb(1.0, 0.95, 0.85),
    sunlight: 17_500.0,
    ambient: [v(0.50, 0.68, 0.92), v(0.76, 0.84, 0.88), v(0.62, 0.55, 0.43)],
    ambient_strength: 1750.0,
    saturation: 1.10,
    shadow_saturation: 0.85,
    highlight_saturation: 1.1,
    water: [[0.30, 0.86, 0.78, 0.42], [0.0, 0.40, 0.58, 0.94]],
    water_depth: 7.0,
    clear_water: true,
    beach: 6.0,
    damp: 0.80,
    bare: 0.30,
    mountains: [v(0.28, 0.44, 0.24), v(0.50, 0.46, 0.43)],
    islands: true,
    disc_color: v(16.0, 14.5, 12.0),
    sun_fog: Color::srgba(1.0, 0.97, 0.9, 0.2),
    cumulus: true,
    cloud_shadows: 0.35,
    landmark: Landmark::Volcano,
    flora: Flora::Palm,
    fleets: [v(-450.0, 330.0, -500.0), v(450.0, 330.0, -500.0)],
    ..GOLDEN
};

/// A thunderstorm at the end of the day: slate cloud rolling low over dark cliffs, rust-coloured
/// heather, and to the north a break of pale gold light on the horizon, with an orbital tether
/// black against it.
const STORM: Look = Look {
    grass: v(0.27, 0.34, 0.25),
    high_grass: v(0.37, 0.36, 0.28),
    rock: [v(0.40, 0.39, 0.40), v(0.30, 0.31, 0.34)],
    dirt: v(0.31, 0.275, 0.235),
    road: v(0.37, 0.345, 0.315),
    sand: v(0.46, 0.44, 0.40),
    flatness: 0.15,
    lush: v(0.82, 0.98, 0.90),
    dry: v(1.42, 1.02, 0.80),
    zenith: Color::srgb(0.17, 0.22, 0.31),
    horizon: Color::srgb(0.47, 0.54, 0.60),
    cloud: [Color::srgb(0.50, 0.56, 0.64), Color::srgb(0.23, 0.27, 0.35)],
    sun: v(10.0, 30.0, -48.0),
    sun_color: Color::srgb(0.98, 0.95, 0.92),
    sunlight: 7_500.0,
    disc: 0.0,
    ambient: [v(0.60, 0.70, 0.86), v(0.72, 0.77, 0.84), v(0.44, 0.43, 0.42)],
    ambient_strength: 1950.0,
    saturation: 1.08,
    contrast: [1.05, 1.2],
    water: [[0.28, 0.44, 0.46, 0.72], [0.05, 0.14, 0.20, 0.95]],
    mountains: [v(0.25, 0.30, 0.27), v(0.29, 0.31, 0.36)],
    sun_fog: Color::srgba(0.95, 0.90, 0.80, 0.25),
    glow: Vec4::new(1.12, 1.00, 0.84, 0.9),
    haze: 0.4,
    craggy: true,
    landmark: Landmark::Tether,
    flora: Flora::Pine,
    fleets: [v(-370.0, 235.0, -440.0), v(370.0, 235.0, -440.0)],
    storm: true,
    ..GOLDEN
};

/// The selected map's look.
pub fn look() -> &'static Look {
    of_map(shared::map::selected())
}

pub fn of_map(id: &str) -> &'static Look {
    match id {
        "narrows" => &STORM,
        "atoll" => &TROPICAL,
        _ => &SUNSET,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bases are at either end of the x axis on every map.
    #[test]
    fn neither_team_fights_into_the_sun() {
        for (id, _) in shared::map::MAPS {
            let look = of_map(id);
            let sun = look.sun.normalize();
            let glare = look.disc > 0.0 && sun.y < 0.7;
            assert!(!glare || sun.x.abs() < 0.3, "{id}: a low sun behind one base ({sun})");
        }
    }
}
